use super::{client, get_keyboard_mode, Event, EventType, Key};
use std::{
	ptr::null_mut,
	sync::atomic::{AtomicPtr, Ordering},
	time::SystemTime,
};
use winapi::{
	shared::{
		minwindef::{LPARAM, LRESULT, WPARAM},
		windef::HHOOK__,
	},
	um::{processthreadsapi::GetCurrentProcessId, winuser::*},
};

static HOOK: AtomicPtr<HHOOK__> = AtomicPtr::new(null_mut());

pub(super) fn attach() {
	detach();
	unsafe {
		let mut pid = 0;
		let thread = GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
		if thread == 0 || pid != GetCurrentProcessId()
		{
			return;
		}
		// WH_KEYBOARD runs after local hooks and RegisterHotKey, before Flutter or the IME.
		let hook = SetWindowsHookExW(WH_KEYBOARD, Some(window_key), null_mut(), thread);
		if hook.is_null()
		{
			hbb_common::log::trace!("Window keyboard hook: {}", std::io::Error::last_os_error());
		}
		HOOK.store(hook, Ordering::Release);
	}
}

pub(super) fn detach() {
	let hook = HOOK.swap(null_mut(), Ordering::AcqRel);
	if !hook.is_null() && unsafe { UnhookWindowsHookEx(hook) } == 0
	{
		hbb_common::log::trace!("Window keyboard unhook: {}", std::io::Error::last_os_error());
	}
}

pub(super) fn receives(key: Key, mode: &str) -> bool {
	!HOOK.load(Ordering::Acquire).is_null() && defer_to_window(key, mode)
}

fn defer_to_window(key: Key, mode: &str) -> bool {
	// System switching keys must stay on the low-level path even when the
	// foreground window never receives a corresponding keyboard message.
	mode == "map"
		&& !matches!(key, Key::MetaLeft | Key::MetaRight | Key::Tab | Key::Escape
			| Key::PrintScreen | Key::CapsLock | Key::NumLock)
}

unsafe extern "system" fn window_key(code: i32, vk: WPARAM, bits: LPARAM) -> LRESULT {
	if code != HC_ACTION || vk == VK_PACKET as usize
	{
		return CallNextHookEx(null_mut(), code, vk, bits);
	}
	let mut scan = ((bits >> 16) & 0xff) as u32;
	// Match rdev's extended scan codes, including right Shift and Num Lock.
	if bits & (1 << 24) != 0 && !matches!(scan, 0x36 | 0x45)
	{
		scan |= 0xe000;
	}
	let key = rdev::get_win_key(vk as u32, scan);
	let mode = get_keyboard_mode();
	if !receives(key, &mode)
	{
		return CallNextHookEx(null_mut(), code, vk, bits);
	}
	let event = Event {
		event_type: if bits & (1 << 31) == 0
		{
			EventType::KeyPress(key)
		}
		else
		{
			EventType::KeyRelease(key)
		},
		platform_code: vk as _,
		position_code: scan,
		time: SystemTime::now(),
		extra_data: GetMessageExtraInfo() as usize,
		unicode: None,
		usb_hid: 0,
	};
	client::process_event(&mode, &event, None);
	1
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn windows_gets_local_hotkeys_before_map_mode_forwards_them() {
		assert!(defer_to_window(Key::F9, "map"));
		assert!(defer_to_window(Key::ControlLeft, "map"));
		assert!(defer_to_window(Key::KeyV, "map"));
		assert!(!defer_to_window(Key::MetaLeft, "map"));
		assert!(!defer_to_window(Key::Tab, "map"));
		assert!(!defer_to_window(Key::F9, "translate"));
	}
}
