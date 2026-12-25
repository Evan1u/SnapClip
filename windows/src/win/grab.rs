//! Takes the shortcuts before any other program can.
//!
//! `RegisterHotKey` is first come, first served. A low-level keyboard hook sees
//! every key earlier than that, so swallowing the shortcut here beats programs
//! that registered it first. Hooks run newest first and Windows silently drops
//! slow ones, so ours is renewed from time to time.
//!
//! While a full-screen game is in front there is no hook at all.
//!
//! Keys other than the shortcuts pass through and are neither stored nor sent.

use super::{sys, MAIN, WM_GAME, WM_GRAB, WM_RECORDED};
use crate::core::hotkey::{self, Action, Grabber, Hotkey};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RENEW_MS: u32 = 5000;
const WM_MASK: u32 = WM_APP + 1;
/// Unassigned key code; no program reacts to it.
const MASK_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Packed shortcuts; 0 is none.
static KEYS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static RECORDING: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCH: AtomicBool = AtomicBool::new(true);
static PAUSED: AtomicBool = AtomicBool::new(false);

thread_local!(static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) });
thread_local!(static GRABBER: RefCell<Grabber> = const { RefCell::new(Grabber::new()) });

/// The hook works, so shortcuts taken by others do not matter.
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}

pub fn set(keys: [Option<Hotkey>; 2]) {
    RECORDING.store(false, Relaxed);
    for (slot, k) in KEYS.iter().zip(keys) {
        slot.store(k.map_or(0, Hotkey::pack), Relaxed);
    }
}

/// Reports the next combination instead, even one that another program owns.
pub fn record() {
    set([None; 2]);
    RECORDING.store(true, Relaxed);
}

/// Whether to let go of the keyboard while a full-screen game is in front.
pub fn pause_in_games(on: bool) {
    WATCH.store(on, Relaxed);
}

/// A full-screen game is in front: no hook, and no shortcut may be registered.
pub fn paused() -> bool {
    PAUSED.load(Relaxed)
}

/// Returns once the hook is in place or has failed.
pub fn start() {
    let (tx, rx) = std::sync::mpsc::channel();
    // Its own thread: a busy user interface must never delay typing.
    std::thread::spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        check();
        SetTimer(None, 0, RENEW_MS, None);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let _ = tx.send(());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_TIMER => check(),
                WM_MASK => tap_mask_key(),
                // Delivers `on_foreground`.
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    });
    let _ = rx.recv();
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    check();
}

/// Renews the hook, or removes it while a game is in front. Some games fill the
/// screen only after coming to the front, so the timer calls this too.
fn check() {
    let game = WATCH.load(Relaxed) && sys::game_in_front();
    // New one first, so that no key slips through.
    let new = if game { None } else { install() };
    if game || new.is_some() {
        if let Some(old) = HOOK.replace(new) {
            let _ = unsafe { UnhookWindowsHookEx(old) };
        }
        ACTIVE.store(new.is_some(), Relaxed);
    }
    if PAUSED.swap(game, Relaxed) != game {
        let main = HWND(MAIN.load(Relaxed) as *mut _);
        let _ = unsafe { PostMessageW(Some(main), WM_GAME, WPARAM(0), LPARAM(0)) };
    }
}

fn install() -> Option<HHOOK> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(inst), 0).ok()
    }
}

/// With the main key swallowed, other programs see modifiers pressed and
/// released on their own: that opens the Start menu (Win), activates menus
/// (Alt) or switches the input language (Ctrl+Shift). Another key in between
/// prevents it.
fn tap_mask_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: MASK_KEY, dwFlags: flags, ..Default::default() } },
    };
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

fn modifiers() -> u32 {
    [(VK_CONTROL, hotkey::CTRL), (VK_MENU, hotkey::ALT), (VK_SHIFT, hotkey::SHIFT), (VK_LWIN, hotkey::WIN), (VK_RWIN, hotkey::WIN)]
        .into_iter()
        .filter(|(vk, _)| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0)
        .fold(0, |mods, (_, bit)| mods | bit)
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let keys = [0, 1].map(|i| Hotkey::unpack(KEYS[i].load(Relaxed)));
        let action = GRABBER.with(|g| {
            g.borrow_mut().on_key(k.vkCode, down, k.time, modifiers, keys, RECORDING.load(Relaxed))
        });
        let report = match action {
            Action::Pass => None,
            Action::Swallow => return LRESULT(1),
            Action::Fire(i) => Some((WM_GRAB, i)),
            Action::Record(h) => {
                RECORDING.store(false, Relaxed);
                Some((WM_RECORDED, h.pack() as usize))
            }
        };
        if let Some((msg, value)) = report {
            unsafe {
                let main = HWND(MAIN.load(Relaxed) as *mut _);
                let _ = PostThreadMessageW(GetCurrentThreadId(), WM_MASK, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(main), msg, WPARAM(value), LPARAM(0));
            }
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}
