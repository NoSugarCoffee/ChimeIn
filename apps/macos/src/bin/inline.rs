use chimein_core::input::{Composition, Edit, TextTarget};
use chimein_macos::{
    boundary, later, on_main, secure_input,
    wire::{self, Op, Payload},
};
use objc2::MainThreadOnly;
use objc2::{
    define_class, msg_send,
    rc::{autoreleasepool, Retained, Weak},
    runtime::{AnyObject, Bool},
    AnyThread, ClassType, MainThreadMarker,
};
use objc2_app_kit::{NSApplication, NSEvent, NSEventType, NSWorkspace};
use objc2_foundation::{NSBundle, NSNotFound, NSRange, NSString};
use objc2_input_method_kit::{IMKInputController, IMKServer};
use std::{
    cell::RefCell,
    ops::Range,
    time::{Duration, Instant},
};

struct Client {
    pid: i32,
    owner: Weak<Controller>,
    proxy: Retained<AnyObject>,
}
fn range(r: NSRange) -> Option<Range<usize>> {
    if r.location == NSNotFound as usize && r.length == 0 {
        return Some(0..0);
    }
    Some(r.location..r.location.checked_add(r.length)?)
}

// IMKInputController.client returns id<IMKTextInput>. The protocol selectors
// below are declared in HIToolbox/IMKTextInput.h and use UTF-16 NSRanges.
impl TextTarget for Client {
    fn focused(&self) -> bool {
        let Some(owner) = self.owner.load() else {
            return false;
        };
        if !is_current(&owner) || secure_input() {
            return false;
        }
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return false;
        };
        let id: Option<Retained<NSString>> = unsafe { msg_send![&*self.proxy, bundleIdentifier] };
        app.processIdentifier() == self.pid && id.is_some() && app.bundleIdentifier() == id
    }
    fn selection(&self) -> Option<Range<usize>> {
        let r: NSRange = unsafe { msg_send![&*self.proxy, selectedRange] };
        if r.location == NSNotFound as usize {
            return None;
        }
        range(r)
    }
    fn marked(&self) -> Option<Range<usize>> {
        range(unsafe { msg_send![&*self.proxy, markedRange] })
    }
    fn read(&self, r: Range<usize>) -> Option<String> {
        let s: Option<Retained<NSString>> = unsafe {
            msg_send![&*self.proxy,stringFromRange:NSRange::new(r.start,r.len()),actualRange:std::ptr::null_mut::<NSRange>()]
        };
        s.map(|v| v.to_string())
    }
    fn replace(&self, text: &str, _: Range<usize>, commit: bool) {
        let s = NSString::from_str(text);
        let prev = NSRange::new(NSNotFound as usize, 0);
        unsafe {
            if commit {
                let _: () = msg_send![&*self.proxy,insertText:&*s,replacementRange:prev];
            } else {
                let _: () = msg_send![&*self.proxy,setMarkedText:&*s,selectionRange:NSRange::new(s.length(),0),replacementRange:prev];
            }
        }
    }
}
struct Lease {
    session: String,
    pid: i32,
    edit: Composition<Client>,
    updated: Instant,
}
thread_local! {
 static OWNER:RefCell<Option<Weak<Controller>>>=const{RefCell::new(None)};
 static LEASE:RefCell<Option<Lease>>=const{RefCell::new(None)};
}
fn owner() -> Option<Retained<Controller>> {
    OWNER.with_borrow(|o| o.as_ref()?.load())
}
fn is_current(c: &Controller) -> bool {
    owner().is_some_and(|v| std::ptr::eq(&*v, c))
}
fn take() -> Option<Lease> {
    LEASE.take()
}
fn cancel() {
    if let Some(mut l) = take() {
        l.edit.finish(None);
    }
}

define_class!(
 #[unsafe(super(IMKInputController))]
 #[thread_kind=MainThreadOnly]
 #[name="ChimeInInputController"]
 struct Controller;
 impl Controller {
    #[unsafe(method(activateServer:))]
    fn activate(&self,sender:Option<&AnyObject>){
        boundary((),||{
            unsafe{let _:()=msg_send![super(self),activateServer:sender];}
            if !is_current(self){take();OWNER.set(Some(Weak::new(self)));}
        })
    }
    #[unsafe(method(deactivateServer:))]
    fn deactivate(&self,sender:Option<&AnyObject>){
        boundary((),||{
            if is_current(self){take();OWNER.set(None);}
            unsafe{let _:()=msg_send![super(self),deactivateServer:sender];}
        })
    }
    #[unsafe(method(handleEvent:client:))]
    fn handle(&self,event:Option<&NSEvent>,_:Option<&AnyObject>)->Bool{
        Bool::new(boundary(false,||{
            if !is_current(self) || !LEASE.with_borrow(Option::is_some){return false}
            let Some(e)=event.filter(|e|e.r#type()==NSEventType::KeyDown) else{return false};
            cancel(); e.keyCode()==53
        }))
    }
    #[unsafe(method(commitComposition:))]
    fn commit(&self,_:Option<&AnyObject>){boundary((),||{if is_current(self){take();}})}
 }
);
fn process(p: Payload) -> Edit {
    let existing = take();
    let Some(c) = owner().filter(|_| !secure_input()) else {
        return Edit::Guarded;
    };
    if p.op == Op::Begin {
        if let Some(mut old) = existing {
            old.edit.finish(None);
            return Edit::Interrupted;
        }
        let proxy: Option<Retained<AnyObject>> = unsafe { msg_send![&*c, client] };
        let Some(proxy) = proxy else {
            return Edit::Guarded;
        };
        let client = Client {
            pid: p.target,
            owner: Weak::from_retained(&c),
            proxy,
        };
        let Some(edit) = Composition::new(client) else {
            return Edit::Guarded;
        };
        LEASE.set(Some(Lease {
            session: p.session,
            pid: p.target,
            updated: Instant::now(),
            edit,
        }));
        return Edit::Applied;
    }
    let Some(mut l) = existing else {
        return Edit::Interrupted;
    };
    if l.pid != p.target || l.session != p.session {
        LEASE.set(Some(l));
        return Edit::Interrupted;
    }
    match p.op {
        Op::Update => {
            let r = l.edit.preview(&p.text);
            if r == Edit::Applied && is_current(&c) {
                l.updated = Instant::now();
                LEASE.set(Some(l));
            }
            r
        }
        Op::Finish => l.edit.finish(Some(&p.text)),
        Op::Cancel => l.edit.finish(None),
        Op::Begin => Edit::Interrupted,
    }
}
fn expire(_: MainThreadMarker) {
    if LEASE.with_borrow(|l| {
        l.as_ref()
            .is_some_and(|l| l.updated.elapsed() > Duration::from_secs(70))
    }) {
        cancel()
    }
    later(Duration::from_secs(1), expire)
}
fn main() -> anyhow::Result<()> {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    let _ = Controller::class();
    let bundle = NSBundle::mainBundle();
    let name = bundle
        .objectForInfoDictionaryKey(&NSString::from_str("InputMethodConnectionName"))
        .and_then(|v| v.downcast::<NSString>().ok())
        .ok_or_else(|| anyhow::anyhow!("Missing IMK connection name"))?;
    let _server = unsafe {
        IMKServer::initWithName_bundleIdentifier(
            IMKServer::alloc(),
            Some(&name),
            Some(&NSString::from_str(wire::INLINE)),
        )
    }
    .ok_or_else(|| anyhow::anyhow!("IMK server unavailable"))?;
    if std::env::args().any(|a| a == "--verify-server") {
        println!("ChimeInInline IMKServer initialized; ChimeInInputController loaded");
        return Ok(());
    }
    let listener = wire::listen()?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            boundary((), || {
                autoreleasepool(|_| {
                    if wire::authenticate(&stream, wire::HOST).is_err() {
                        return;
                    }
                    let Ok(p) = wire::receive(&mut stream) else {
                        return;
                    };
                    let start = Instant::now();
                    let (tx, rx) = std::sync::mpsc::channel();
                    on_main(move |_| {
                        let result = if start.elapsed() < Duration::from_millis(400) {
                            boundary(Edit::Uncertain, || process(p))
                        } else {
                            Edit::Interrupted
                        };
                        let _ = tx.send(result);
                    });
                    let _ = wire::reply(
                        &mut stream,
                        rx.recv_timeout(Duration::from_millis(500))
                            .unwrap_or(Edit::Uncertain),
                    );
                })
            });
        }
    });
    expire(mtm);
    app.run();
    Ok(())
}
