//! Instrument app discovery from a fake Applications folder, and the PRK-4 fallback.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use xl_control_hub_app::registry::{self, Link, Registry};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-registry-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // Resolved up front: apps report their canonical path (macOS temp is a /var -> /private/var link).
    fs::canonicalize(dir).unwrap()
}

/// A bundle `<root>/<folder>` whose Info.plist has `bundle_id` and, if given, the marker dict.
fn fake_app(root: &Path, folder: &str, bundle_id: &str, marker: Option<(&str, &str)>) {
    let contents = root.join(folder).join("Contents");
    fs::create_dir_all(&contents).unwrap();
    let marker = marker.map_or(String::new(), |(name, link)| {
        format!(
            "<key>AvocadoHubInstrument</key><dict><key>name</key><string>{name}</string>\
             <key>link</key><string>{link}</string></dict>"
        )
    });
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\
         <key>CFBundleIdentifier</key><string>{bundle_id}</string>{marker}</dict></plist>\n"
    );
    fs::write(contents.join("Info.plist"), plist).unwrap();
}

#[test]
fn finds_marked_apps_and_skips_the_rest() {
    let root = temp_root("scan");
    fake_app(&root, "PRK-4.app", "com.avocado.prk4", Some(("PRK-4", "prk4-socket")));
    fake_app(&root, "TRI BASS.app", "com.avocado.tribass", Some(("TRI BASS", "prk4-socket")));
    fake_app(&root, "Safari.app", "com.apple.Safari", None);
    fake_app(&root, "Drums.app", "com.avocado.drums", Some(("DRUMS", "tcp")));
    fake_app(&root, "Blank.app", "com.avocado.blank", Some(("  ", "prk4-socket")));
    let apps = registry::scan(std::slice::from_ref(&root));
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["PRK-4", "TRI BASS"]);
    assert_eq!(apps[1].bundle_id, "com.avocado.tribass");
    assert_eq!(apps[1].bundle, root.join("TRI BASS.app"));
    assert_eq!(apps[1].link, Link::Prk4Socket);
    assert!(apps.iter().all(|a| a.name != "DRUMS"), "an unknown link (tcp) is skipped");
    assert!(apps[1].matches(root.join("TRI BASS.app").to_str().unwrap()));
    assert!(!apps[1].matches("/elsewhere/TRI BASS.app"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_same_bundle_id_in_two_folders_is_listed_once_first_folder_wins() {
    let (system, user) = (temp_root("sys"), temp_root("user"));
    fake_app(&system, "TRI BASS.app", "com.avocado.tribass", Some(("TRI BASS", "prk4-socket")));
    fake_app(&user, "TRI BASS copy.app", "com.avocado.tribass", Some(("TRI BASS OLD", "prk4-socket")));
    let apps = registry::scan(&[system.clone(), user.clone(), PathBuf::from("/nonexistent-xlch")]);
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].bundle, system.join("TRI BASS.app"));
    let _ = (fs::remove_dir_all(system), fs::remove_dir_all(user));
}

#[test]
fn prk4_falls_back_until_a_marked_prk4_is_installed() {
    let other = registry::scan(&[]);
    assert_eq!(registry::with_fallback(other), vec![registry::prk4_fallback()]);
    let root = temp_root("fallback");
    fake_app(&root, "PRK-4.app", "com.avocado.prk4", Some(("PRK-4", "prk4-socket")));
    fake_app(&root, "ZED.app", "com.avocado.zed", Some(("ZED", "prk4-socket")));
    let apps = registry::with_fallback(registry::scan(std::slice::from_ref(&root)));
    assert_eq!(apps.iter().filter(|a| a.bundle_id == registry::PRK4_BUNDLE_ID).count(), 1, "no duplicate PRK-4");
    assert_eq!(apps[0].bundle, root.join("PRK-4.app"), "the installed copy replaces the fallback");
    let _ = fs::remove_dir_all(root);
}

fn settle(registry: &mut Registry, now: Instant) {
    registry.poll(now);
    let deadline = Instant::now() + Duration::from_secs(5);
    while registry.scanning() {
        assert!(Instant::now() < deadline, "scan never finished");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_new_install_shows_up_on_the_next_poll() {
    let root = temp_root("poll");
    let mut registry = Registry::new(vec![root.clone()]);
    let start = Instant::now();
    settle(&mut registry, start);
    assert_eq!(registry.apps(), vec![registry::prk4_fallback()]);
    // mtime granularity: make sure the folder's stamp moves
    std::thread::sleep(Duration::from_millis(20));
    fake_app(&root, "ZED.app", "com.avocado.zed", Some(("ZED", "prk4-socket")));
    settle(&mut registry, start + Duration::from_secs(1));
    assert_eq!(registry.apps().len(), 1, "not rechecked before the poll interval");
    settle(&mut registry, start + registry::POLL);
    let names: Vec<String> = registry.apps().into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["PRK-4", "ZED"]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_app_with_no_plist_yet_is_picked_up_by_a_later_poll() {
    let root = temp_root("halfcopy");
    fs::create_dir_all(root.join("ZED.app/Contents")).unwrap();
    let mut registry = Registry::new(vec![root.clone()]);
    let start = Instant::now();
    settle(&mut registry, start);
    assert_eq!(registry.apps(), vec![registry::prk4_fallback()]);
    // The install finishes inside the bundle: the Applications folder's mtime does not move.
    fake_app(&root, "ZED.app", "com.avocado.zed", Some(("ZED", "prk4-socket")));
    settle(&mut registry, start + registry::POLL);
    let names: Vec<String> = registry.apps().into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["PRK-4", "ZED"]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rescans_for_a_half_installed_app_are_bounded() {
    let root = temp_root("halfcopy-bounded");
    fs::create_dir_all(root.join("ZED.app/Contents")).unwrap();
    let mut registry = Registry::new(vec![root.clone()]);
    let start = Instant::now();
    settle(&mut registry, start);
    for n in 1..=u32::from(registry::MAX_RETRIES) {
        settle(&mut registry, start + registry::POLL * n);
    }
    fake_app(&root, "ZED.app", "com.avocado.zed", Some(("ZED", "prk4-socket")));
    settle(&mut registry, start + registry::POLL * 10);
    assert_eq!(registry.apps(), vec![registry::prk4_fallback()], "retries used up, no further scan");
    let _ = fs::remove_dir_all(root);
}

static PANIC_SCANS: AtomicUsize = AtomicUsize::new(0);

fn panicking_scan(_: &[PathBuf]) -> registry::Scan {
    PANIC_SCANS.fetch_add(1, Ordering::SeqCst);
    panic!("scan failed on purpose");
}

#[test]
fn a_panicking_scan_does_not_stop_scanning_for_good() {
    let root = temp_root("panic");
    let mut registry = Registry::with_scanner(vec![root.clone()], panicking_scan);
    let start = Instant::now();
    settle(&mut registry, start);
    assert!(!registry.scanning());
    settle(&mut registry, start + registry::POLL);
    assert_eq!(PANIC_SCANS.load(Ordering::SeqCst), 2, "the panic asked for a retry");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_hung_child_is_killed_at_the_timeout() {
    let began = Instant::now();
    let mut sleeper = Command::new("/bin/sleep");
    sleeper.arg("30");
    assert_eq!(registry::stdout_within(sleeper, Duration::from_millis(200)), None);
    assert!(began.elapsed() < Duration::from_secs(5), "took {:?}", began.elapsed());
    let mut echo = Command::new("/bin/echo");
    echo.arg("hi");
    assert_eq!(registry::stdout_within(echo, Duration::from_secs(5)).as_deref(), Some("hi\n"));
}

#[test]
fn a_nested_app_is_found_but_a_bare_folder_and_a_bundle_interior_are_not() {
    let root = temp_root("nested");
    let deep = root.join("Avocado/Hardware Companions");
    fake_app(&deep, "DFAM Companion.app", "com.avocado.dfam", Some(("DFAM", "prk4-socket")));
    fake_app(&root, "NotAnApp", "com.avocado.folder", Some(("FOLDER", "prk4-socket")));
    fake_app(&root.join("Host.app/Contents/Inside"), "Inner.app", "com.avocado.inner", Some(("INNER", "prk4-socket")));
    fake_app(&root.join("a/b/c/d"), "TooDeep.app", "com.avocado.deep", Some(("DEEP", "prk4-socket")));
    fake_app(&root.join("a/b/c"), "Depth3.app", "com.avocado.d3", Some(("D3", "prk4-socket")));
    let apps = registry::scan(std::slice::from_ref(&root));
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["D3", "DFAM"]);
    assert_eq!(apps[1].bundle, deep.join("DFAM Companion.app"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_hidden_temp_app_is_skipped() {
    let root = temp_root("hidden");
    let folder = root.join("Avocado");
    fake_app(&folder, ".DFAM Companion.new.app", "com.avocado.dfam", Some(("DFAM", "prk4-socket")));
    fake_app(&root.join(".hidden"), "Secret.app", "com.avocado.secret", Some(("SECRET", "prk4-socket")));
    assert!(registry::scan(std::slice::from_ref(&root)).is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_change_inside_a_subfolder_triggers_a_rescan() {
    let root = temp_root("subpoll");
    let folder = root.join("Avocado/Hardware Companions");
    fs::create_dir_all(&folder).unwrap();
    let mut registry = Registry::new(vec![root.clone()]);
    let start = Instant::now();
    settle(&mut registry, start);
    std::thread::sleep(Duration::from_millis(20));
    fake_app(&folder, "DFAM Companion.app", "com.avocado.dfam", Some(("DFAM", "prk4-socket")));
    settle(&mut registry, start + registry::POLL);
    let names: Vec<String> = registry.apps().into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["PRK-4", "DFAM"]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn same_named_apps_in_two_places_are_told_apart() {
    let root = temp_root("twins");
    fake_app(&root, "TRI BASS.app", "com.avocado.tribass", Some(("TRI BASS", "prk4-socket")));
    fake_app(&root.join("Avocado"), "TRI BASS.app", "com.avocado.tribass2", Some(("TRI BASS 2", "prk4-socket")));
    let apps = registry::scan(std::slice::from_ref(&root));
    assert_eq!(apps.len(), 2);
    let (top, nested) = (&apps[0], &apps[1]);
    let (top_path, nested_path) = (top.bundle.to_str().unwrap(), nested.bundle.to_str().unwrap());
    assert!(top.matches(top_path) && !top.matches(nested_path));
    assert!(nested.matches(nested_path) && !nested.matches(top_path));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_app_under_a_symlinked_folder_matches_its_resolved_pid_path() {
    let root = temp_root("link-target");
    let real = root.join("real");
    fake_app(&real, "Linked.app", "com.avocado.linked", Some(("LINKED", "prk4-socket")));
    let link = root.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let apps = registry::scan(std::slice::from_ref(&link));
    assert_eq!(apps.len(), 1);
    let resolved = fs::canonicalize(real.join("Linked.app")).unwrap();
    assert!(apps[0].matches(resolved.to_str().unwrap()));
    assert!(apps[0].matches(link.join("Linked.app").to_str().unwrap()));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn symlinked_folders_and_loops_are_not_walked() {
    let root = temp_root("links");
    let elsewhere = temp_root("links-elsewhere");
    fake_app(&elsewhere, "Far.app", "com.avocado.far", Some(("FAR", "prk4-socket")));
    std::os::unix::fs::symlink(&elsewhere, root.join("big")).unwrap();
    fs::create_dir_all(root.join("loop")).unwrap();
    std::os::unix::fs::symlink(&root, root.join("loop/back")).unwrap();
    let (bundles, folders) = registry::bundles_and_folders(&root);
    assert!(bundles.is_empty());
    assert!(folders.iter().all(|f| !f.starts_with(root.join("big")) && !f.ends_with("back")));
    assert_eq!(folders.len(), 2, "root and loop only: {folders:?}");
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(elsewhere);
}

#[test]
fn drums_tcp_marker_is_discovered() {
    let root = temp_root("drums-tcp");
    fake_app(&root, "AVOCADO DRUMS.app", "com.avocadev.avocado-drums", Some(("LAUNCHCONTROL DRUMS", "drums-tcp")));
    let apps = registry::scan(std::slice::from_ref(&root));
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].name, "LAUNCHCONTROL DRUMS");
    assert_eq!(apps[0].link, Link::DrumsTcp);
    assert_eq!(apps[0].bundle, root.join("AVOCADO DRUMS.app"));
    assert_eq!(Link::parse("drums-tcp"), Some(Link::DrumsTcp));
}
