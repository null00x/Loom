use super::{
    audio::lock,
    file_watch::{FileWatch, Signature},
};
use rustix::{event::Timespec, fs::inotify::WatchFlags};
use safer_ffi::prelude::*;
use std::{env, ffi::OsString, path::PathBuf, sync::Mutex};

const ZONE: &str = "/etc/localtime";
const REPLACED: WatchFlags = WatchFlags::ONLYDIR
    .union(WatchFlags::CREATE)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO);
const SETTLE: Timespec = Timespec { tv_sec: 0, tv_nsec: 250_000_000 };

static WATCH: Mutex<Option<FileWatch>> = Mutex::new(None);

fn zone_file(given: Option<OsString>) -> Option<PathBuf> {
    given.is_none().then(|| ZONE.into())
}

fn follow(file: PathBuf, changed: impl Fn() + Send + 'static) -> Option<FileWatch> {
    let (zone, mut last) = (file.clone(), Signature::new(&file));
    let report = move || {
        let now = Signature::new(&zone);
        if now != last {
            last = now;
            changed();
        }
    };
    FileWatch::start("loom-zone-watch", REPLACED, None, Some(SETTLE), move || vec![file.clone()], report)
}

#[ffi_export]
pub fn loom_region_observe(changed: extern "C" fn()) {
    let watch = zone_file(env::var_os("TZ")).and_then(|file| follow(file, move || changed()));
    let previous = std::mem::replace(&mut *lock(&WATCH), watch);
    drop(previous);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test_folder::TestFolder;
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    struct Zone {
        folder: TestFolder,
        changes: Arc<AtomicU32>,
        watch: Option<FileWatch>,
    }

    impl Zone {
        fn new(file: &str) -> Self {
            let folder = TestFolder::new();
            for name in ["New_York", "Tokyo", "Moscow"] {
                folder.write(name, name);
            }
            let changes = Arc::new(AtomicU32::new(0));
            let mut zone = Self { folder, changes, watch: None };
            zone.link("New_York");
            let count = zone.changes.clone();
            zone.watch = follow(zone.folder.path(file).into(), move || _ = count.fetch_add(1, Ordering::SeqCst));
            assert!(zone.watch.is_some());
            zone
        }

        fn link(&self, name: &str) {
            symlink(self.folder.path(name), self.folder.path("localtime.new")).unwrap();
            fs::rename(self.folder.path("localtime.new"), self.folder.path("localtime")).unwrap();
        }

        fn reports(&self, count: u32) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.changes.load(Ordering::SeqCst) < count && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            thread::sleep(Duration::from_millis(750));
            assert_eq!(self.changes.load(Ordering::SeqCst), count);
        }
    }

    #[test]
    fn every_zone_put_in_place_by_a_rename_is_one_change() {
        let zone = Zone::new("localtime");
        for (count, name) in (1..).zip(["Tokyo", "Moscow", "New_York"]) {
            zone.link(name);
            zone.reports(count);
        }
    }

    #[test]
    fn several_zones_in_a_row_are_one_change() {
        let zone = Zone::new("localtime");
        for name in ["Tokyo", "New_York", "Moscow", "Tokyo", "Moscow"] {
            zone.link(name);
        }
        zone.reports(1);
    }

    #[test]
    fn a_folder_that_changes_around_the_same_zone_reports_nothing() {
        let zone = Zone::new("localtime");
        zone.folder.write("resolv.conf", "nameserver");
        zone.link("New_York");
        zone.reports(0);
        zone.link("Tokyo");
        zone.reports(1);
    }

    #[test]
    fn another_file_with_the_same_name_is_a_change() {
        let zone = Zone::new("Moscow");
        fs::remove_file(zone.folder.path("Moscow")).unwrap();
        zone.folder.write("Moscow", "another zone");
        zone.reports(1);
    }

    #[test]
    fn repeated_slashes_name_the_same_folder() {
        for (file, name) in [("/é", "é"), ("//sub//é", "sub/é")] {
            let zone = Zone::new(file);
            zone.folder.write(name, "Tokyo");
            zone.reports(1);
        }
    }

    #[test]
    fn a_dropped_watch_reports_nothing() {
        let mut zone = Zone::new("localtime");
        zone.link("Tokyo");
        zone.watch = None;
        zone.link("Moscow");
        zone.reports(0);
    }

    #[test]
    fn a_zone_named_by_the_environment_is_left_alone() {
        assert_eq!(zone_file(Some("Asia/Tokyo".into())), None);
        assert_eq!(zone_file(Some("".into())), None);
        assert_eq!(zone_file(None), Some(ZONE.into()));
    }
}
