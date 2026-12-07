//! Start a native drag of a file out of the editor, so a DAW can take a rendered WAV / AIFF like a file
//! dragged from Finder. A web view cannot do this itself: the page asks (`drag`) while the mouse button is
//! still down and the plugin starts an `NSDraggingSession` from the event Cocoa is currently handling.
//! macOS only; elsewhere it reports failure and the page shows where the file was saved.

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)] // the objc macros test a cfg of their own
pub fn start_file_drag(path: &str) -> Result<(), &'static str> {
    use cocoa::base::{id, nil};
    use cocoa::foundation::{NSPoint, NSRect, NSSize, NSString};
    use objc::declare::ClassDecl;
    use objc::runtime::{Object, Protocol, Sel};
    use objc::{class, msg_send, sel, sel_impl};
    use std::sync::OnceLock;

    /// The object that answers the dragging session's "what may be done with it" question (copy only).
    /// One instance lives for the process, so the session never holds a dangling source.
    fn source() -> id {
        static SOURCE: OnceLock<usize> = OnceLock::new();
        *SOURCE.get_or_init(|| unsafe {
            extern "C" fn mask(_: &Object, _: Sel, _session: id, _context: isize) -> usize {
                1 // NSDragOperationCopy
            }
            let mut decl = ClassDecl::new("KickLabFileDragSource", class!(NSObject)).expect("drag source class");
            if let Some(p) = Protocol::get("NSDraggingSource") {
                decl.add_protocol(p);
            }
            decl.add_method(
                sel!(draggingSession:sourceOperationMaskForDraggingContext:),
                mask as extern "C" fn(&Object, Sel, id, isize) -> usize,
            );
            let cls = decl.register();
            let obj: id = msg_send![cls, new];
            obj as usize
        }) as id
    }

    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        // The editor's message loop runs on a timer, so Cocoa is usually not inside a mouse event by now.
        // Use the current event when it is one, otherwise build a "left mouse dragged" event at the pointer
        // (the button is still down: the page sends `drag` on mouse-down).
        let cur: id = msg_send![app, currentEvent];
        let cur_kind: usize = if cur == nil { 0 } else { msg_send![cur, type] };
        let (event, window) = if cur != nil && (cur_kind == 1 || cur_kind == 6) && {
            let w: id = msg_send![cur, window];
            w != nil
        } {
            let w: id = msg_send![cur, window];
            (cur, w)
        } else {
            let screen: NSPoint = msg_send![class!(NSEvent), mouseLocation];
            // the front-most visible window under the pointer (the plugin window floats above Live's own)
            let windows: id = msg_send![app, orderedWindows];
            let count: usize = msg_send![windows, count];
            let mut found: id = nil;
            for i in 0..count {
                let w: id = msg_send![windows, objectAtIndex: i];
                let visible: bool = msg_send![w, isVisible];
                let frame: NSRect = msg_send![w, frame];
                if visible
                    && screen.x >= frame.origin.x
                    && screen.x < frame.origin.x + frame.size.width
                    && screen.y >= frame.origin.y
                    && screen.y < frame.origin.y + frame.size.height
                {
                    found = w;
                    break;
                }
            }
            if found == nil {
                found = msg_send![app, keyWindow];
            }
            if found == nil {
                return Err("no window under the pointer");
            }
            let rect = NSRect::new(screen, NSSize::new(0.0, 0.0));
            let in_win: NSRect = msg_send![found, convertRectFromScreen: rect];
            let number: isize = msg_send![found, windowNumber];
            let info: id = msg_send![class!(NSProcessInfo), processInfo];
            let t: f64 = msg_send![info, systemUptime];
            let ev: id = msg_send![class!(NSEvent),
                mouseEventWithType: 6usize
                location: in_win.origin
                modifierFlags: 0usize
                timestamp: t
                windowNumber: number
                context: nil
                eventNumber: 0isize
                clickCount: 1isize
                pressure: 1.0f32];
            if ev == nil {
                return Err("could not build a mouse event");
            }
            (ev, found)
        };
        let view: id = msg_send![window, contentView];
        if view == nil {
            return Err("window has no content view");
        }
        let ns_path = NSString::alloc(nil).init_str(path);
        let url: id = msg_send![class!(NSURL), fileURLWithPath: ns_path];
        let item: id = msg_send![class!(NSDraggingItem), alloc];
        let item: id = msg_send![item, initWithPasteboardWriter: url];
        let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let icon: id = msg_send![workspace, iconForFile: ns_path];
        let at: NSPoint = msg_send![event, locationInWindow];
        let at: NSPoint = msg_send![view, convertPoint: at fromView: nil];
        let frame = NSRect::new(NSPoint::new(at.x - 24.0, at.y - 24.0), NSSize::new(48.0, 48.0));
        let _: () = msg_send![item, setDraggingFrame: frame contents: icon];
        let items: id = msg_send![class!(NSArray), arrayWithObject: item];
        let _: id = msg_send![view, beginDraggingSessionWithItems: items event: event source: source()];
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn start_file_drag(_path: &str) -> Result<(), &'static str> {
    Err("native drag is only implemented on macOS")
}
