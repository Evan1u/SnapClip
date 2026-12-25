//! Self-update: download from GitHub, verify, swap the executable, restart.

use crate::core::lang::{Message, tr};
use crate::{message, trf};
use super::sys::wide;
use super::{post, App, Cmd, Event};
use crate::core::update::{self, Release};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::NIM_MODIFY;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://api.github.com/repos/Evan1u/SnapClip/releases?per_page=100";
const MAX_BYTES: usize = 64 << 20;

type Res<T> = std::result::Result<T, String>;

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Res<Handle> {
        if h.is_null() {
            return Err(offline(Error::from_thread()));
        }
        Ok(Handle(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn offline(e: Error) -> String {
    trf!("无法连接 GitHub（{:#010x}）", "Couldn't connect to GitHub ({:#010x})", e.code().0)
}

/// Blocking HTTPS GET. WinHTTP follows redirects but never down to HTTP.
fn get(url: &str) -> Res<Vec<u8>> {
    let rest = url.strip_prefix("https://").ok_or(tr("更新地址不安全", "The update address is not secure"))?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(tr("更新地址无效", "The update address is invalid"))?);
    let (host, path) = (wide(host), wide(path));
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("SnapClip-Updater"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0,
        ))?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000).map_err(offline)?;
        let server = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(offline)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(offline)?;

        let (mut status, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(),
            Some(&mut status as *mut _ as *mut _), &mut n, std::ptr::null_mut(),
        )
        .map_err(offline)?;
        if status != 200 {
            return Err(trf!("GitHub 返回错误 {status}", "GitHub returned error {status}"));
        }

        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let mut n = 0;
            WinHttpReadData(request.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).map_err(offline)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > MAX_BYTES {
                return Err(tr("更新包过大", "The update is too large").into());
            }
        }
    }
}

pub fn sha256(data: &[u8]) -> Res<[u8; 32]> {
    let mut out = [0; 32];
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    r.ok().map(|_| out).map_err(|e| e.message())
}

/// Builds started from cargo's output folder must not replace themselves.
pub fn supported() -> bool {
    std::env::current_exe().is_ok_and(|e| !e.with_file_name(".cargo-lock").exists())
}

pub fn check() -> Res<Option<Release>> {
    update::newer(&get(RELEASES)?, VERSION)
}

/// Saves the verified build next to the running one and returns its path.
pub fn download(release: &Release) -> Res<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    stage(&exe, &get(&release.url)?, release)
}

/// Same folder, so that the final rename cannot cross volumes.
pub fn stage(exe: &Path, data: &[u8], release: &Release) -> Res<PathBuf> {
    if sha256(data)? != release.sha256 {
        return Err(tr("更新包校验失败，已丢弃", "The update failed its checksum and was discarded").into());
    }
    let staged = exe.with_extension("update.exe");
    std::fs::write(&staged, data).map_err(|e| trf!("无法写入 SnapClip 所在文件夹：{e}", "Couldn't write to the SnapClip folder: {e}"))?;
    // Proves that the file starts here, and that installing it cannot loop
    // because someone forgot to raise the version before releasing.
    let ok = Command::new(&staged).args(["--verify-version", &release.version]).status().is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_file(&staged);
        return Err(tr("更新包无法运行或版本不符，已丢弃", "The update doesn't run or has the wrong version, and was discarded").into());
    }
    Ok(staged)
}

fn backup_of(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

/// Windows allows renaming a running executable, only not deleting it.
pub fn swap(exe: &Path, staged: &Path) -> Res<()> {
    let backup = backup_of(exe);
    let _ = std::fs::remove_file(&backup);
    let failed = |e: std::io::Error| trf!("无法替换 SnapClip：{e}", "Couldn't replace SnapClip: {e}");
    std::fs::rename(exe, &backup).map_err(failed)?;
    std::fs::rename(staged, exe).map_err(|e| {
        let _ = std::fs::rename(&backup, exe);
        failed(e)
    })
}

/// Swaps the files and starts the new version, which waits for us to exit.
pub fn install(staged: &Path) -> Res<()> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    swap(&exe, staged)?;
    let pid = std::process::id().to_string();
    if let Err(e) = Command::new(&exe).args(["--background", "--after-update", &pid]).spawn() {
        let _ = std::fs::rename(&exe, staged);
        let _ = std::fs::rename(backup_of(&exe), &exe);
        return Err(trf!("新版本无法启动，已恢复原版本：{e}", "The new version didn't start, so the previous one was restored: {e}"));
    }
    Ok(())
}

/// Handles the updater's own arguments. Returns an exit code for a process
/// that should do nothing else.
pub fn startup(args: &[String]) -> Option<i32> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    if let Some(expected) = value("--verify-version") {
        return Some((expected != VERSION) as i32);
    }
    if let Some(pid) = value("--after-update").and_then(|p| p.parse().ok()) {
        unsafe {
            if let Ok(old) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(old, 15_000);
                let _ = CloseHandle(old);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(backup_of(&exe));
        }
    }
    None
}

// MARK: scheduling

const TIMER: usize = 1;
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_FAILED: Duration = Duration::from_secs(15 * 60);
const RETRY_BUSY: Duration = Duration::from_secs(60);

pub enum Progress {
    Checked(Res<Option<Release>>),
    Downloaded(Release, Res<PathBuf>),
}

#[derive(Default)]
pub struct Updater {
    pub status: Message,
    pub found: Option<Release>,
    pub busy: bool,
    staged: Option<PathBuf>,
    /// The user asked for it, so restart even if history is lost.
    wanted: bool,
    checked: Option<Instant>,
}

impl App {
    pub(super) fn start_updates(&mut self) {
        if !supported() {
            self.cx.update.status = message!("开发版本不会自动更新。", "Development builds don't update themselves.");
        } else if self.cx.settings.auto_update {
            self.check_update();
        } else {
            self.cx.update.status = message!("自动更新已关闭。", "Automatic updates are off.");
        }
    }

    pub(super) fn set_auto_update(&mut self, on: bool) {
        self.cx.settings.auto_update = on;
        self.cx.settings.save();
        unsafe {
            let _ = KillTimer(Some(self.cx.main), TIMER);
        }
        self.start_updates();
        self.refresh();
    }

    fn update_later(&self, after: Duration) {
        if self.cx.settings.auto_update {
            unsafe { SetTimer(Some(self.cx.main), TIMER, after.as_millis() as u32, None) };
        }
    }

    pub(super) fn update_timer(&mut self) {
        let due = self.cx.update.checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY);
        if self.cx.update.staged.is_some() && !due {
            self.try_install();
        } else {
            self.check_update();
        }
    }

    pub(super) fn check_update(&mut self) {
        if self.cx.update.busy || !supported() {
            return;
        }
        self.cx.update.busy = true;
        self.cx.update.status = message!("正在检查更新…", "Checking for updates…");
        std::thread::spawn(|| post(Event::Update(Progress::Checked(check()))));
        self.refresh();
    }

    /// The user clicked "update": restart as soon as the file is ready.
    pub(super) fn install_update(&mut self) {
        self.cx.update.wanted = true;
        if self.cx.update.staged.is_some() {
            self.try_install();
        } else {
            self.download_update();
        }
        self.refresh();
    }

    fn download_update(&mut self) {
        let u = &mut self.cx.update;
        let (false, Some(release)) = (u.busy, u.found.clone()) else { return };
        u.busy = true;
        u.status = message!("正在下载 v{}…", "Downloading v{}…", release.version);
        std::thread::spawn(move || {
            let result = download(&release);
            post(Event::Update(Progress::Downloaded(release, result)));
        });
    }

    pub(super) fn on_update(&mut self, p: Progress) {
        self.cx.update.busy = false;
        match p {
            Progress::Checked(Ok(found)) => {
                let u = &mut self.cx.update;
                u.checked = Some(Instant::now());
                if found != u.found {
                    u.staged = None;
                }
                u.found = found;
                match &u.found {
                    None => u.status = message!("已是最新版本。", "SnapClip is up to date."),
                    Some(r) => u.status = message!("新版本 v{} 可用。", "Version {} is available.", r.version),
                }
                self.tray(NIM_MODIFY);
                self.update_later(CHECK_EVERY);
                if self.cx.update.staged.is_some() {
                    self.try_install();
                } else if self.cx.settings.auto_update {
                    self.download_update();
                }
            }
            Progress::Downloaded(release, Ok(staged)) => {
                self.cx.update.found = Some(release);
                self.cx.update.staged = Some(staged);
                self.try_install();
            }
            Progress::Checked(Err(e)) | Progress::Downloaded(_, Err(e)) => self.update_failed(e),
        }
        self.refresh();
    }

    fn update_failed(&mut self, e: String) {
        self.cx.update.status = e.into();
        self.cx.update.staged = None;
        self.cx.update.wanted = false;
        // The next attempt starts over with a fresh check.
        self.cx.update.checked = None;
        self.update_later(RETRY_FAILED);
    }

    fn try_install(&mut self) {
        let Some(staged) = self.cx.update.staged.clone() else { return };
        let allowed = if self.cx.update.wanted {
            self.idle()
        } else {
            self.cx.settings.auto_update && self.nothing_to_lose()
        };
        if !allowed {
            self.cx.update.status = message!("更新已就绪，空闲且没有截图记录时安装。", "Ready. Installs when idle with no recent shots.");
            return self.update_later(RETRY_BUSY);
        }
        match install(&staged) {
            Ok(()) => self.cx.cmds.push(Cmd::Quit),
            Err(e) => self.update_failed(e),
        }
    }
}
