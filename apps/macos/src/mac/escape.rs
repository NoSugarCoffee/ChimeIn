use super::{emit, Key};
use chimein_macos::boundary;
use std::{cell::Cell, ffi::c_void, ptr::null_mut};
type Handle = *mut c_void;

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}
#[repr(C)]
#[derive(Default, Copy, Clone, Eq, PartialEq)]
struct HotKey {
    signature: u32,
    id: u32,
}
const ESCAPE: HotKey = HotKey {
    signature: u32::from_be_bytes(*b"CHIM"),
    id: 2,
};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Handle;
    fn RegisterEventHotKey(
        code: u32,
        mods: u32,
        id: HotKey,
        target: Handle,
        options: u32,
        out: *mut Handle,
    ) -> i32;
    fn UnregisterEventHotKey(key: Handle) -> i32;
    fn InstallEventHandler(
        target: Handle,
        callback: extern "C" fn(Handle, Handle, Handle) -> i32,
        n: u32,
        kinds: *const EventType,
        user: Handle,
        out: *mut Handle,
    ) -> i32;
    fn GetEventParameter(
        event: Handle,
        name: u32,
        ty: u32,
        actual: *mut u32,
        len: u32,
        size: *mut u32,
        data: Handle,
    ) -> i32;
}
extern "C" fn pressed(_: Handle, event: Handle, _: Handle) -> i32 {
    let mut id = HotKey::default();
    if event.is_null()
        || unsafe {
            GetEventParameter(
                event,
                u32::from_be_bytes(*b"----"),
                u32::from_be_bytes(*b"hkid"),
                null_mut(),
                size_of::<HotKey>() as u32,
                null_mut(),
                (&raw mut id).cast(),
            )
        } != 0
        || id != ESCAPE
    {
        return -9874;
    }
    boundary(-9874, || {
        emit(Key::Cancel);
        0
    })
}
thread_local! {static KEY:Cell<Handle>=const{Cell::new(null_mut())};}
pub fn install() {
    let kind = EventType {
        class: u32::from_be_bytes(*b"keyb"),
        kind: 5,
    };
    unsafe {
        InstallEventHandler(
            GetApplicationEventTarget(),
            pressed,
            1,
            &kind,
            null_mut(),
            null_mut(),
        );
    }
}
pub fn listen(active: bool) {
    if active && KEY.get().is_null() {
        let mut handle = null_mut();
        if unsafe {
            RegisterEventHotKey(53, 0, ESCAPE, GetApplicationEventTarget(), 0, &mut handle)
        } == 0
        {
            KEY.set(handle)
        }
    } else if !active && !KEY.get().is_null() {
        unsafe {
            UnregisterEventHotKey(KEY.replace(null_mut()));
        }
    }
}
