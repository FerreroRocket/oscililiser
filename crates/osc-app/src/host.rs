//! Phase 11 process model: the control panel (no flags) and the visualiser (`--visualise`) are separate
//! processes. The panel drives the visualiser through [`ChildHost`] (the `osc_settings::Host` contract).
//!
//! - **One of each.** [`InstanceLock`]: a lock file beside the settings file (`visualiser.lock`,
//!   `panel.lock`) holding the owner's PID. On Windows the file is held open without write sharing, so it
//!   is "held" exactly while the process lives (crash-safe); elsewhere the PID is checked for liveness.
//! - **Output.** The child writes stdout/stderr to `visualiser.log` beside the settings file (not a pipe:
//!   the visualiser outlives the panel, and printing into a closed pipe would kill it). A thread tails
//!   the log for the latest line, which [`osc_settings::HostStatus::message`] shows.
//! - **Stop = kill**, except while DMX lights are on: a killed visualiser would leave them lit. So then the
//!   panel first asks it to end through a stop file (`visualiser.stop`, see [`watch_stop`]). A visualiser started elsewhere (an earlier panel, or by hand) is found through its
//!   lock and stopped by PID.

use osc_core::Config;
use osc_core::config::DisplayMode;
use osc_settings::{Host, HostStatus, Store};
use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `CREATE_NO_WINDOW`: no console window for a child we spawn (the visualiser's output goes to the log).
/// Release builds are GUI-subsystem anyway; this covers debug builds and `taskkill`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The panel creates this beside the settings file to end the visualiser politely.
const STOP_FILE: &str = "visualiser.stop";
/// How long the visualiser gets for that.
const STOP_WAIT: Duration = Duration::from_millis(1500);

/// The lock / log file `name` beside the settings file.
pub fn beside(settings: &Path, name: &str) -> PathBuf {
    settings.with_file_name(name)
}

/// The panel's status-bar mode for a config, e.g. `"edge + sync-out"`.
pub fn mode_label(c: &Config) -> String {
    let mode = match c.display.mode {
        DisplayMode::Fullscreen => "fullscreen",
        DisplayMode::Edge => "edge",
        DisplayMode::Windowed => "windowed",
    };
    if c.audio.sync_out.enabled {
        format!("{mode} + sync-out")
    } else {
        mode.to_owned()
    }
}

/// The visualiser's side of a polite stop: when the panel creates the stop file, turn the DMX lights off
/// and end the process.
pub fn watch_stop(settings: &Path) {
    let path = beside(settings, STOP_FILE);
    // Left over from a visualiser that had to be killed.
    let _ = std::fs::remove_file(&path);
    let r = std::thread::Builder::new()
        .name("stop-file".into())
        .spawn(move || {
            while !path.exists() {
                std::thread::sleep(Duration::from_millis(100));
            }
            crate::dmx::lights_out();
            let _ = std::fs::remove_file(&path);
            std::process::exit(0);
        });
    if let Err(e) = r {
        errln!("can't watch for the panel's stop: {e}");
    }
}

/// Is process `pid` alive? (Non-Windows; on Windows the lock file itself answers.)
#[cfg(not(windows))]
fn pid_alive(pid: u32) -> bool {
    if Path::new("/proc").is_dir() {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Kill process `pid` (a visualiser this panel didn't start).
fn kill_pid(pid: u32) {
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
    };
    #[cfg(not(windows))]
    let r = Command::new("kill")
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(e) = r {
        errln!("can't stop process {pid}: {e}");
    }
}

/// A single-instance lock (see the module docs). Released when dropped or when the process ends.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl InstanceLock {
    /// Take the lock, or `Err(pid)` with the holder's PID (`0` if unknown).
    pub fn acquire(path: &Path) -> Result<InstanceLock, u32> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            match std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .share_mode(FILE_SHARE_READ)
                .open(path)
            {
                Ok(mut f) => {
                    let _ = write!(f, "{}", std::process::id());
                    let _ = f.flush();
                    Ok(InstanceLock { _file: f })
                }
                Err(_) => Err(InstanceLock::holder(path).unwrap_or(0)),
            }
        }
        #[cfg(not(windows))]
        {
            if let Some(pid) = InstanceLock::holder(path) {
                return Err(pid);
            }
            let mut f = File::create(path).map_err(|_| 0u32)?;
            let _ = write!(f, "{}", std::process::id());
            let _ = f.flush();
            Ok(InstanceLock {
                _file: f,
                path: path.to_owned(),
            })
        }
    }

    /// The PID holding the lock at `path`, if a live process holds it.
    pub fn holder(path: &Path) -> Option<u32> {
        let read_pid = || -> Option<u32> {
            let mut s = String::new();
            File::open(path).ok()?.read_to_string(&mut s).ok()?;
            s.trim().parse().ok()
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const ERROR_SHARING_VIOLATION: i32 = 32;
            if !path.exists() {
                return None;
            }
            // Held = another handle denies write sharing. Probe without truncating.
            match std::fs::OpenOptions::new()
                .write(true)
                .share_mode(7) // read | write | delete
                .open(path)
            {
                Ok(_) => None,
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                    Some(read_pid().unwrap_or(0))
                }
                Err(_) => None,
            }
        }
        #[cfg(not(windows))]
        {
            read_pid().filter(|&pid| pid_alive(pid))
        }
    }
}

#[cfg(not(windows))]
impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Follow a log file and keep its latest non-empty line. Polls every 150 ms on its own thread.
struct LogTail {
    latest: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
}

impl LogTail {
    fn spawn(path: PathBuf) -> LogTail {
        let latest = Arc::new(Mutex::new(String::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s) = (latest.clone(), stop.clone());
        let _ = std::thread::Builder::new()
            .name("visualiser-log".into())
            .spawn(move || {
                let mut pos = 0u64;
                let mut partial = String::new();
                let mut buf = Vec::new();
                while !s.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(150));
                    let Ok(mut f) = File::open(&path) else {
                        continue;
                    };
                    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                    if len < pos {
                        // Truncated: a new run.
                        pos = 0;
                        partial.clear();
                    }
                    if len == pos || f.seek(SeekFrom::Start(pos)).is_err() {
                        continue;
                    }
                    buf.clear();
                    if f.read_to_end(&mut buf).is_err() {
                        continue;
                    }
                    pos += buf.len() as u64;
                    partial.push_str(&String::from_utf8_lossy(&buf));
                    if let Some(end) = partial.rfind('\n') {
                        if let Some(line) = partial[..end]
                            .lines()
                            .map(str::trim)
                            .rfind(|l| !l.is_empty())
                            && let Ok(mut m) = l.lock()
                        {
                            *m = line.to_owned();
                        }
                        partial.drain(..=end);
                    }
                }
            });
        LogTail { latest, stop }
    }

    fn latest(&self) -> String {
        self.latest.lock().map(|m| m.clone()).unwrap_or_default()
    }

    fn set(&self, s: &str) {
        if let Ok(mut m) = self.latest.lock() {
            *m = s.to_owned();
        }
    }
}

impl Drop for LogTail {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// (outputs, inputs).
type DeviceNames = (Vec<String>, Vec<String>);

/// [`Host`] that runs the visualiser as a child process: `current_exe() --visualise --settings <file>`.
pub struct ChildHost {
    program: PathBuf,
    args: Vec<OsString>,
    settings: Option<PathBuf>,
    lock: PathBuf,
    log: PathBuf,
    child: Option<Child>,
    mode: String,
    tail: LogTail,
    /// How our last child ended, if it failed by itself.
    exit: Option<String>,
    /// Cached foreign-instance probe (status() is called every panel frame).
    foreign: (Instant, Option<u32>),
    devices: Option<(Instant, DeviceNames)>,
}

impl Default for ChildHost {
    fn default() -> Self {
        ChildHost::new()
    }
}

impl ChildHost {
    /// Run `current_exe() --visualise` against the standard settings file.
    pub fn new() -> ChildHost {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("osc-app"));
        let settings = osc_settings::default_path().ok();
        let mut h = ChildHost::with_command(exe, vec!["--visualise".into()], None);
        if let Some(s) = settings {
            h = h.with_settings(&s);
        }
        h
    }

    /// Run `program args… [--settings <file>]`, with the lock and log beside `settings` (or in the temp
    /// folder without one). For tests and custom launchers.
    pub fn with_command(
        program: PathBuf,
        args: Vec<OsString>,
        settings: Option<&Path>,
    ) -> ChildHost {
        let anchor = settings.map(Path::to_owned).unwrap_or_else(|| {
            std::env::temp_dir()
                .join("oscililiser")
                .join("settings.toml")
        });
        let log = beside(&anchor, "visualiser.log");
        ChildHost {
            program,
            args,
            settings: settings.map(Path::to_owned),
            lock: beside(&anchor, "visualiser.lock"),
            tail: LogTail::spawn(log.clone()),
            log,
            child: None,
            mode: String::new(),
            exit: None,
            foreign: (Instant::now() - Duration::from_secs(10), None),
            devices: None,
        }
    }

    /// Use another settings file (passed to the child as `--settings`).
    pub fn with_settings(self, settings: &Path) -> ChildHost {
        ChildHost::with_command(self.program, self.args, Some(settings))
    }

    /// The mode the saved settings ask for.
    fn saved_mode(&self) -> Result<String, String> {
        let store = match &self.settings {
            Some(p) => Store::open(p)?,
            None => Store::open_default()?,
        };
        Ok(mode_label(&store.config()))
    }

    /// A live visualiser we didn't start (probed at most every 0.5 s).
    fn foreign_pid(&mut self) -> Option<u32> {
        if self.foreign.0.elapsed() > Duration::from_millis(500) {
            self.foreign = (Instant::now(), InstanceLock::holder(&self.lock));
        }
        self.foreign.1
    }

    /// Our child, if it is still running.
    fn child_running(&mut self) -> bool {
        let Some(child) = &mut self.child else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                self.child = None;
                if !status.success() {
                    self.exit = Some(status.to_string());
                }
                false
            }
            Err(_) => false,
        }
    }

    /// If real lights are on, ask the visualiser to turn them off and end, and give it a moment to.
    fn ask_to_stop(&mut self) {
        let store = match &self.settings {
            Some(p) => Store::open(p),
            None => Store::open_default(),
        };
        if !store.is_ok_and(|s| s.config().dmx.enabled) {
            return;
        }
        let path = beside(&self.lock, STOP_FILE);
        if File::create(&path).is_err() {
            return;
        }
        let asked = Instant::now();
        while asked.elapsed() < STOP_WAIT {
            let running = match &mut self.child {
                Some(c) => matches!(c.try_wait(), Ok(None)),
                None => InstanceLock::holder(&self.lock).is_some(),
            };
            if !running {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_file(&path);
    }

    fn spawn(&mut self) -> Result<Child, String> {
        if let Some(dir) = self.log.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let log =
            File::create(&self.log).map_err(|e| format!("creating {}: {e}", self.log.display()))?;
        let log2 = log
            .try_clone()
            .map_err(|e| format!("{}: {e}", self.log.display()))?;
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        if let Some(s) = &self.settings {
            cmd.arg("--settings").arg(s);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log2));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.spawn()
            .map_err(|e| format!("starting {}: {e}", self.program.display()))
    }
}

impl Host for ChildHost {
    fn start(&mut self) {
        if self.child_running() {
            return;
        }
        if let Some(pid) = self.foreign_pid() {
            self.tail
                .set(&format!("already running (pid {pid}); using that one"));
            return;
        }
        self.mode = match self.saved_mode() {
            Ok(m) => m,
            Err(e) => {
                self.tail.set(&format!("settings: {e}"));
                return;
            }
        };
        self.exit = None;
        self.tail.set("starting…");
        match self.spawn() {
            Ok(c) => self.child = Some(c),
            Err(e) => self.tail.set(&e),
        }
    }

    fn stop(&mut self) {
        if self.child.is_some() || InstanceLock::holder(&self.lock).is_some() {
            self.ask_to_stop();
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            self.tail.set("stopped");
        } else if let Some(pid) = InstanceLock::holder(&self.lock) {
            kill_pid(pid);
            // Give the OS a moment to release the lock, so a following start() doesn't see it.
            for _ in 0..20 {
                if InstanceLock::holder(&self.lock).is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            self.tail.set("stopped");
        }
        self.foreign = (Instant::now() - Duration::from_secs(10), None);
    }

    fn status(&mut self) -> HostStatus {
        if self.child_running() {
            return HostStatus {
                running: true,
                mode: self.mode.clone(),
                message: self.tail.latest(),
            };
        }
        if self.foreign_pid().is_some() {
            if self.mode.is_empty() {
                self.mode = self.saved_mode().unwrap_or_default();
            }
            return HostStatus {
                running: true,
                mode: self.mode.clone(),
                message: self.tail.latest(),
            };
        }
        let latest = self.tail.latest();
        HostStatus {
            running: false,
            mode: String::new(),
            message: match &self.exit {
                Some(e) => format!("exited ({e}): {latest}"),
                None => latest,
            },
        }
    }

    fn serial_ports(&mut self) -> Vec<String> {
        crate::dmx::port_names()
    }

    fn devices(&mut self) -> (Vec<String>, Vec<String>) {
        if let Some((at, d)) = &self.devices
            && at.elapsed() < Duration::from_secs(3)
        {
            return d.clone();
        }
        let d = list_device_names();
        self.devices = Some((Instant::now(), d.clone()));
        d
    }
}

/// cpal output and input device names.
pub fn list_device_names() -> (Vec<String>, Vec<String>) {
    use cpal::traits::HostTrait;
    let host = cpal::default_host();
    let names = |it: Option<Vec<cpal::Device>>| -> Vec<String> {
        it.unwrap_or_default()
            .iter()
            .map(crate::sync::device_name)
            .collect()
    };
    (
        names(host.output_devices().ok().map(|d| d.collect())),
        names(host.input_devices().ok().map(|d| d.collect())),
    )
}

/// F1 in the visualiser: open the control panel unless one is already open.
pub fn open_panel(settings: &Path) {
    if let Some(pid) = InstanceLock::holder(&beside(settings, "panel.lock")) {
        outln!("control panel already open (pid {pid})");
        return;
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            outln!("can't find our own executable to open the panel: {e}");
            return;
        }
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--settings")
        .arg(settings)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.spawn() {
        Ok(_) => outln!("control panel opened"),
        Err(e) => outln!("can't open the control panel: {e}"),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("osc-app-host-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn mode_labels() {
        let mut c: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        assert_eq!(mode_label(&c), "windowed");
        c.display.mode = DisplayMode::Edge;
        c.audio.sync_out.enabled = true;
        assert_eq!(mode_label(&c), "edge + sync-out");
    }

    #[test]
    fn instance_lock() {
        let dir = temp_dir("lock");
        let path = dir.join("visualiser.lock");
        assert_eq!(InstanceLock::holder(&path), None);
        let lock = InstanceLock::acquire(&path).unwrap();
        assert_eq!(InstanceLock::holder(&path), Some(std::process::id()));
        assert_eq!(
            InstanceLock::acquire(&path).unwrap_err(),
            std::process::id()
        );
        drop(lock);
        assert_eq!(InstanceLock::holder(&path), None);
        // A stale lock (dead PID) is taken over.
        std::fs::write(&path, "4000000000").unwrap();
        assert_eq!(InstanceLock::holder(&path), None);
        let _lock = InstanceLock::acquire(&path).unwrap();
    }

    fn wait_for(h: &mut ChildHost, f: impl Fn(&HostStatus) -> bool) -> HostStatus {
        for _ in 0..100 {
            let s = h.status();
            if f(&s) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        h.status()
    }

    #[test]
    fn child_host_lifecycle() {
        let dir = temp_dir("child");
        let settings = dir.join("settings.toml");
        std::fs::write(&settings, "[display]\nmode = \"edge\"\n").unwrap();
        // A stand-in visualiser: prints two lines, then waits. `$2` is the settings path we pass.
        let mut h = ChildHost::with_command(
            "sh".into(),
            vec![
                "-c".into(),
                "echo first; echo \"capturing from $2\"; sleep 30".into(),
                "sh".into(),
            ],
            Some(&settings),
        );
        assert!(!h.status().running);
        h.start();
        let s = wait_for(&mut h, |s| s.message.starts_with("capturing"));
        assert!(s.running);
        assert_eq!(s.mode, "edge");
        assert!(s.message.ends_with("settings.toml"), "{}", s.message);
        let pid = h.child.as_ref().unwrap().id();
        h.start(); // reuses the running child
        assert_eq!(h.child.as_ref().unwrap().id(), pid);
        h.stop();
        assert!(!h.status().running);
        assert_eq!(h.status().message, "stopped");
        // A child that exits by itself.
        let mut h2 = ChildHost::with_command(
            "sh".into(),
            vec!["-c".into(), "echo oops; exit 3".into()],
            Some(&settings),
        );
        h2.start();
        let s = wait_for(&mut h2, |s| !s.running && s.message.contains("oops"));
        assert!(!s.running);
        assert!(s.message.contains("exited"), "{}", s.message);
    }

    /// With real lights on, the child gets to turn them off itself; one that won't is killed.
    #[test]
    fn stop_asks_first_when_real_lights_are_on() {
        let dir = temp_dir("polite");
        let settings = dir.join("settings.toml");
        std::fs::write(&settings, "[dmx]\nenabled = true\n").unwrap();
        let script = "d=$(dirname \"$2\"); echo up; \
                      while [ ! -e \"$d/visualiser.stop\" ]; do sleep 0.02; done; echo dark > \"$d/dark\"";
        for (script, polite) in [(script, true), ("echo up; sleep 30", false)] {
            let args = ["-c", script, "sh"].map(OsString::from).to_vec();
            let mut h = ChildHost::with_command("sh".into(), args, Some(&settings));
            h.start();
            wait_for(&mut h, |s| s.message == "up");
            let t = Instant::now();
            h.stop();
            assert!(!h.status().running);
            assert_eq!(t.elapsed() < STOP_WAIT, polite);
            assert_eq!(std::fs::remove_file(dir.join("dark")).is_ok(), polite);
            assert!(!dir.join(STOP_FILE).exists());
        }
    }

    #[test]
    fn child_host_sees_a_foreign_visualiser() {
        let dir = temp_dir("foreign");
        let settings = dir.join("settings.toml");
        let mut h = ChildHost::with_command("false".into(), vec![], Some(&settings));
        // Someone else (here: this test process) holds the visualiser lock.
        let _lock = InstanceLock::acquire(&beside(&settings, "visualiser.lock")).unwrap();
        let s = h.status();
        assert!(s.running);
        assert_eq!(s.mode, "windowed");
        h.start();
        assert!(h.child.is_none(), "doesn't start a second visualiser");
    }
}
