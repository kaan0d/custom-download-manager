//! Links and files dropped on the main window. Browsers hand dragged links over through OLE
//! drag and drop (the "UniformResourceLocatorW" format, else text), which egui doesn't expose
//! (it only takes dropped files): the window gets its own `IDropTarget` (`win32::ole`, D-008).

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering};

/// What was dropped: an address or a file path.
pub type Dropped = String;

/// Links and files dropped on the main window, through its own OLE `IDropTarget`.
pub struct Drops {
    rx: Receiver<Dropped>,
    tx: Sender<Dropped>,
    /// Something droppable is being dragged over the window (highlight).
    over: Arc<AtomicBool>,
    ole: Option<crate::win32::ole::Registration>,
}

impl Default for Drops {
    fn default() -> Self {
        let (tx, rx) = channel();
        Drops {
            rx,
            tx,
            over: Arc::new(AtomicBool::new(false)),
            ole: None,
        }
    }
}

impl Drops {
    /// What was dropped on the window titled `title` since the last call (it is registered
    /// as a drop target once it exists).
    pub fn poll(&mut self, ctx: &egui::Context, title: &str) -> Vec<Dropped> {
        if self.ole.is_none() {
            self.ole = crate::win32::ole::Registration::new(
                title,
                self.tx.clone(),
                self.over.clone(),
                ctx,
            );
        }
        self.rx.try_iter().collect()
    }

    /// Something droppable is over the window.
    pub fn over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}
