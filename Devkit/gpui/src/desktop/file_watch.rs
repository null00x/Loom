use rustix::{
    event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::{Errno, write},
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    mem::MaybeUninit,
    os::{fd::OwnedFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

#[derive(PartialEq)]
pub struct Signature {
    target: Option<PathBuf>,
    file: Option<(PathBuf, u64, i64, i64, u64)>,
}

impl Signature {
    pub fn new(path: &Path) -> Self {
        let file = fs::canonicalize(path).ok().zip(fs::metadata(path).ok());
        Self {
            target: fs::read_link(path).ok(),
            file: file.map(|(path, data)| (path, data.size(), data.mtime(), data.mtime_nsec(), data.ino())),
        }
    }
}

struct WatchSet {
    fd: OwnedFd,
    mask: WatchFlags,
    watches: HashMap<PathBuf, (i32, (u64, u64))>,
}

impl WatchSet {
    fn new(mask: WatchFlags) -> Option<Self> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        Some(Self { fd, mask, watches: HashMap::new() })
    }

    fn remove_path(&mut self, path: &Path) {
        if let Some((wd, _)) = self.watches.remove(path)
            && !self.watches.values().any(|(other, _)| *other == wd)
        {
            let _ = inotify::remove_watch(&self.fd, wd);
        }
    }

    fn drop_descriptors(&mut self, gone: &HashSet<i32>, remove_kernel: &HashSet<i32>) {
        self.watches.retain(|_, (wd, _)| !gone.contains(wd));
        for wd in remove_kernel {
            let _ = inotify::remove_watch(&self.fd, *wd);
        }
    }

    fn follow(&mut self, files: &[PathBuf]) {
        for file in files {
            let Some(parent) = file.parent() else { continue };
            loop {
                let mut added_ancestor = None;
                let mut previous: Option<&Path> = None;
                for dir in parent.ancestors() {
                    if dir.as_os_str().is_empty() {
                        break;
                    }
                    let Ok(metadata) = fs::metadata(dir) else {
                        self.remove_path(dir);
                        previous = Some(dir);
                        continue;
                    };
                    let identity = (metadata.dev(), metadata.ino());
                    if self.watches.get(dir).map(|(_, old)| *old) != Some(identity) {
                        self.remove_path(dir);
                        if let Ok(wd) = inotify::add_watch(&self.fd, dir, self.mask) {
                            self.watches.insert(dir.to_path_buf(), (wd, identity));
                            if dir != parent {
                                added_ancestor = previous;
                            }
                        }
                    }
                    if self.watches.contains_key(dir) {
                        break;
                    }
                    previous = Some(dir);
                }
                if !added_ancestor.is_some_and(Path::exists) {
                    break;
                }
            }
        }
    }

    fn drain(&mut self) {
        let mut buffer = [MaybeUninit::<u8>::uninit(); 4096];
        let mut gone = HashSet::new();
        let mut remove_kernel = HashSet::new();
        let mut reader = inotify::Reader::new(&self.fd, &mut buffer);
        loop {
            match reader.next() {
                Ok(event) => {
                    let flags = event.events();
                    if flags.intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF | ReadFlags::IGNORED) {
                        gone.insert(event.wd());
                        if flags.contains(ReadFlags::MOVE_SELF) && !flags.contains(ReadFlags::IGNORED) {
                            remove_kernel.insert(event.wd());
                        }
                    }
                }
                Err(Errno::AGAIN) | Err(Errno::INTR) => break,
                Err(_) => break,
            }
        }
        if !gone.is_empty() {
            self.drop_descriptors(&gone, &remove_kernel);
        }
    }
}

pub struct FileWatch {
    stop: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl FileWatch {
    pub fn start(
        name: &str,
        mask: WatchFlags,
        fallback: Option<Timespec>,
        settle: Option<Timespec>,
        files: impl Fn() -> Vec<PathBuf> + Send + 'static,
        mut changed: impl FnMut() + Send + 'static,
    ) -> Option<Self> {
        let stop = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).ok()?;
        let stop_reader = stop.try_clone().ok()?;
        let mut watch = WatchSet::new(mask);
        if let Some(set) = watch.as_mut() {
            set.follow(&files());
        }
        if fallback.is_none() && watch.as_ref().is_none_or(|set| set.watches.is_empty()) {
            return None;
        }
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                loop {
                    let ready = if let Some(set) = watch.as_ref().filter(|set| !set.watches.is_empty()) {
                        let mut fds = [PollFd::new(&stop_reader, PollFlags::IN), PollFd::new(&set.fd, PollFlags::IN)];
                        match poll(&mut fds, None) {
                            Err(Errno::INTR) => continue,
                            Err(_) => break,
                            Ok(_) if fds[0].revents().contains(PollFlags::IN) => break,
                            Ok(_) => fds[1].revents().contains(PollFlags::IN),
                        }
                    } else {
                        let mut fds = [PollFd::new(&stop_reader, PollFlags::IN)];
                        match poll(&mut fds, fallback.as_ref()) {
                            Err(Errno::INTR) => continue,
                            Err(_) => break,
                            Ok(_) if fds[0].revents().contains(PollFlags::IN) => break,
                            Ok(_) => true,
                        }
                    };
                    if ready {
                        loop {
                            if let Some(set) = watch.as_mut() {
                                set.drain();
                                set.follow(&files());
                            }
                            let Some((set, settle)) = watch.as_ref().zip(settle.as_ref()) else { break };
                            let mut fds = [PollFd::new(&stop_reader, PollFlags::IN), PollFd::new(&set.fd, PollFlags::IN)];
                            match poll(&mut fds, Some(settle)) {
                                Ok(0) => break,
                                Err(Errno::INTR) => {}
                                Err(_) => return,
                                Ok(_) if fds[0].revents().contains(PollFlags::IN) => return,
                                Ok(_) => {}
                            }
                        }
                        changed();
                    }
                }
            })
            .ok()?;
        Some(Self { stop, thread: Some(thread) })
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        let _ = write(&self.stop, &1u64.to_ne_bytes());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
