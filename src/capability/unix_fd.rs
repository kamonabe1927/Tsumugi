//! Unix DenyAll. Only the mount supplied by the host may follow links.
use super::*;
use rustix::{
    fs::{self, AtFlags, Dir, FileType, Mode, OFlags},
    io::{Errno, retry_on_intr as retry},
};
use std::{
    ffi::{CStr, CString},
    os::fd::{AsFd, BorrowedFd, OwnedFd},
};

fn failed(_: Errno) -> AdapterError {
    host_err("filesystem operation failed")
}

fn search() -> OFlags {
    #[cfg(target_os = "linux")]
    let access = OFlags::PATH;
    // Darwin sys/fcntl.h: O_SEARCH = O_EXEC | O_DIRECTORY.
    #[cfg(target_os = "macos")]
    let access = OFlags::from_bits_retain(0x40000000);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let access = OFlags::RDONLY;
    access | OFlags::DIRECTORY | OFlags::CLOEXEC
}

pub(super) struct Root(Option<OwnedFd>);

impl Root {
    pub(super) fn new(base: &std::path::Path) -> Self {
        Self(retry(|| fs::open(base, search(), Mode::empty())).ok())
    }
    fn fd(&self) -> Result<BorrowedFd<'_>, AdapterError> {
        self.0
            .as_ref()
            .map(AsFd::as_fd)
            .ok_or_else(|| host_err("root unavailable"))
    }
    pub(super) fn parent<'a>(
        &self,
        path: &'a RelativePath,
    ) -> Result<(Parent<'_>, &'a str), AdapterError> {
        let mut dir = Parent::Root(self.fd()?);
        let Some((last, parts)) = path.components.split_last() else {
            return Ok((dir, "."));
        };
        for part in parts {
            dir = Parent::Child(
                retry(|| {
                    fs::openat(
                        dir.as_fd(),
                        part.as_str(),
                        search() | OFlags::NOFOLLOW,
                        Mode::empty(),
                    )
                })
                .map_err(failed)?,
            );
        }
        Ok((dir, last))
    }
    pub(super) fn open_file(
        &self,
        path: &RelativePath,
        request: OpenFileRequest,
    ) -> Result<std::fs::File, AdapterError> {
        let (dir, name) = self.parent(path)?;
        dir.open(name, request)
    }
    pub(super) fn create_dir(&self, path: &RelativePath) -> Result<(), AdapterError> {
        let (dir, name) = self.parent(path)?;
        retry(|| fs::mkdirat(&dir, name, Mode::from_raw_mode(0o777))).map_err(failed)
    }
    pub(super) fn metadata(
        &self,
        path: &RelativePath,
        follow: bool,
    ) -> Result<PublicMetadata, AdapterError> {
        let stat = if path.components.is_empty() {
            let fd = self.fd()?;
            retry(|| fs::fstat(fd))
        } else {
            let (dir, name) = self.parent(path)?;
            stat_at(&dir, name)
        }
        .map_err(failed)?;
        let kind = kind(&stat);
        if follow && kind == EntryKind::Symlink {
            return Err(host_err("symlink denied"));
        }
        Ok(PublicMetadata {
            kind,
            size_bytes: stat.st_size as u64,
            readonly: stat.st_mode & 0o222 == 0,
        })
    }
    pub(super) fn list(
        &self,
        path: &RelativePath,
        max: Option<NonZeroU64>,
    ) -> Result<Vec<DirectoryEntry>, AdapterError> {
        let (parent, name) = self.parent(path)?;
        let mut dir = Listing::open(&parent, name)?;
        let mut out = Vec::new();
        while let Some(name) = dir.next().map_err(|_| AdapterError::DirectoryReadFailed)? {
            let name = name
                .into_string()
                .map_err(|_| AdapterError::NonUtf8EntryName)?;
            let stat = dir
                .fd()
                .and_then(|fd| stat_at(fd, name.as_str()))
                .map_err(|_| AdapterError::DirectoryReadFailed)?;
            out.push(DirectoryEntry {
                name,
                kind: kind(&stat),
            });
            if max.is_some_and(|n| out.len() as u64 >= n.get()) {
                break;
            }
        }
        Ok(out)
    }
    pub(super) fn remove(&self, path: &RelativePath, how: RemoveKind) -> Result<(), AdapterError> {
        if path.components.is_empty() {
            return Err(host_err("cannot remove root"));
        }
        let (dir, name) = self.parent(path)?;
        match how {
            RemoveKind::EmptyDirectory => unlink(&dir, name, AtFlags::REMOVEDIR),
            RemoveKind::FileOrSymlink => unlink(&dir, name, AtFlags::empty()),
            RemoveKind::Tree => match kind(&stat_at(&dir, name).map_err(failed)?) {
                EntryKind::Symlink => unlink(&dir, name, AtFlags::empty()),
                EntryKind::Directory => remove_tree(&dir, name),
                _ => Err(host_err("not a directory")),
            },
        }
    }
    pub(super) fn rename(
        &self,
        from: &RelativePath,
        to: &RelativePath,
        replace: bool,
    ) -> Result<(), AdapterError> {
        if from.components.is_empty() || to.components.is_empty() {
            return Err(host_err("cannot rename root"));
        }
        let (src, a) = self.parent(from)?;
        let (dst, b) = self.parent(to)?;
        if kind(&stat_at(&src, a).map_err(failed)?) == EntryKind::Symlink {
            return Err(host_err("source symlink"));
        }
        match stat_at(&dst, b) {
            Ok(st) if replace && kind(&st) != EntryKind::Symlink => (),
            Err(Errno::NOENT) => (),
            _ => return Err(host_err("destination denied")),
        }
        retry(|| fs::renameat(&src, a, &dst, b)).map_err(failed)
    }
}

pub(super) enum Parent<'a> {
    Root(BorrowedFd<'a>),
    Child(OwnedFd),
}
impl AsFd for Parent<'_> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        match self {
            Self::Root(fd) => *fd,
            Self::Child(fd) => fd.as_fd(),
        }
    }
}
impl Parent<'_> {
    pub(super) fn open(
        &self,
        name: &str,
        request: OpenFileRequest,
    ) -> Result<std::fs::File, AdapterError> {
        let write = |mode| {
            OFlags::WRONLY
                | match mode {
                    WriteMode::Append => OFlags::APPEND,
                    WriteMode::Truncate => OFlags::TRUNC,
                }
        };
        let flags = match request {
            OpenFileRequest::ReadExisting => OFlags::RDONLY,
            OpenFileRequest::WriteExisting { mode } => write(mode),
            OpenFileRequest::CreateNew { mode } => write(mode) | OFlags::CREATE | OFlags::EXCL,
            OpenFileRequest::Upsert { mode } => write(mode) | OFlags::CREATE,
        } | OFlags::NOFOLLOW
            | OFlags::CLOEXEC;
        retry(|| fs::openat(self, name, flags, Mode::from_raw_mode(0o666)))
            .map(std::fs::File::from)
            .map_err(failed)
    }
}

fn kind(st: &fs::Stat) -> EntryKind {
    match FileType::from_raw_mode(st.st_mode) {
        FileType::RegularFile => EntryKind::File,
        FileType::Directory => EntryKind::Directory,
        FileType::Symlink => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
}
fn stat_at(fd: impl AsFd, name: impl rustix::path::Arg + Copy) -> rustix::io::Result<fs::Stat> {
    retry(|| fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW))
}
fn unlink(
    fd: impl AsFd,
    name: impl rustix::path::Arg + Copy,
    flags: AtFlags,
) -> Result<(), AdapterError> {
    retry(|| fs::unlinkat(&fd, name, flags)).map_err(failed)
}

// `Dir` owns the fd used for both enumeration and relative operations.
// `Dir::read_from` would reopen `.`, which needs search permission and a second fd.
struct Listing(Dir);
impl Listing {
    fn open(fd: impl AsFd, name: impl rustix::path::Arg + Copy) -> Result<Self, AdapterError> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = retry(|| fs::openat(&fd, name, flags, Mode::empty())).map_err(failed)?;
        Dir::new(fd).map(Self).map_err(failed)
    }
    fn fd(&self) -> rustix::io::Result<BorrowedFd<'_>> {
        self.0.fd()
    }
    fn read_entry(&mut self) -> Option<rustix::io::Result<fs::DirEntry>> {
        #[cfg(test)]
        {
            read_fault::read(&mut self.0)
        }
        #[cfg(not(test))]
        self.0.read()
    }
    fn next(&mut self) -> rustix::io::Result<Option<CString>> {
        loop {
            // rustix Dir reports EOF after a read error. Retrying EINTR here
            // would silently accept a partial listing.
            let Some(entry) = self.read_entry().transpose()? else {
                return Ok(None);
            };
            let name = entry.file_name();
            if name != c"." && name != c".." {
                #[cfg(test)]
                read_fault::entry_seen();
                return Ok(Some(name.to_owned()));
            }
        }
    }
}

// Each frame retains its directory until all descendants have been unlinked.
// Names stay in OS encoding, including entries that cannot be listed as UTF-8.
fn remove_tree(parent: &Parent<'_>, name: &str) -> Result<(), AdapterError> {
    let mut stack = vec![(
        Listing::open(parent, name)?,
        CString::new(name).map_err(|_| host_err("invalid name"))?,
    )];
    while let Some((dir, _)) = stack.last_mut() {
        if let Some(child) = dir.next().map_err(failed)? {
            let entry: &CStr = &child;
            let fd = dir.fd().map_err(failed)?;
            if kind(&stat_at(fd, entry).map_err(failed)?) == EntryKind::Directory {
                let sub = Listing::open(fd, entry)?;
                stack.push((sub, child));
            } else {
                unlink(fd, entry, AtFlags::empty())?;
            }
        } else {
            let (_, finished) = stack
                .pop()
                .ok_or_else(|| host_err("missing directory frame"))?;
            let fd = match stack.last() {
                Some((dir, _)) => dir.fd().map_err(failed)?,
                None => parent.as_fd(),
            };
            unlink(fd, finished.as_c_str(), AtFlags::REMOVEDIR)?;
        }
    }
    Ok(())
}

// Model rustix Dir: after a read error, the next read reports EOF.
#[cfg(test)]
pub(super) mod read_fault {
    use super::*;
    use std::cell::Cell;
    #[derive(Clone, Copy)]
    enum State {
        Off,
        First,
        Interrupt,
        Eof,
    }
    thread_local! { static STATE: Cell<State> = const { Cell::new(State::Off) }; }

    pub(in crate::capability) fn after_first<T>(list: impl FnOnce() -> T) -> T {
        STATE.set(State::First);
        let result = list();
        assert!(matches!(STATE.replace(State::Off), State::Eof));
        result
    }

    pub(super) fn entry_seen() {
        if matches!(STATE.get(), State::First) {
            STATE.set(State::Interrupt);
        }
    }

    pub(super) fn read(dir: &mut Dir) -> Option<rustix::io::Result<fs::DirEntry>> {
        match STATE.get() {
            State::Interrupt => {
                STATE.set(State::Eof);
                Some(Err(Errno::INTR))
            }
            State::Eof => None,
            _ => dir.read(),
        }
    }
}
