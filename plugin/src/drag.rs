//! Start a native drag of a file out of the editor, so a DAW can take a rendered WAV / AIFF like a file
//! dragged from Finder. A web view cannot do this itself: the page asks (`drag`) while the mouse button is
//! still down and the plugin starts an `NSDraggingSession` from the event Cocoa is currently handling.
//! macOS only; elsewhere it reports failure and the page shows where the file was saved.

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)] // the objc macros test a cfg of their own
pub fn start_file_drag(path: &str) -> bool {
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
        let event: id = msg_send![app, currentEvent];
        if event == nil {
            return false;
        }
        // 1 = left mouse down, 6 = left mouse dragged: a drag can only start from those
        let kind: usize = msg_send![event, type];
        if kind != 1 && kind != 6 {
            return false;
        }
        let window: id = msg_send![event, window];
        if window == nil {
            return false;
        }
        let view: id = msg_send![window, contentView];
        if view == nil {
            return false;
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
        true
    }
}

#[cfg(not(target_os = "macos"))]
pub fn start_file_drag(_path: &str) -> bool {
    false
}
