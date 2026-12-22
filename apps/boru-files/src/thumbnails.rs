//! Async off-thread thumbnail loader delivering raw image bytes safely to GTK main loop.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use gtk4::gdk;
use gtk4::glib;
use gtk4::Picture;

const MAX_INLINE_IMAGE_BYTES: u64 = 5 * 1024 * 1024;

struct ThumbRequest {
    gen: u64,
    path: PathBuf,
}

struct ThumbResult {
    gen: u64,
    path: PathBuf,
    bytes: Vec<u8>,
}

pub struct ThumbLoader {
    tx: Sender<ThumbRequest>,
    pending: Rc<RefCell<HashMap<PathBuf, Vec<Picture>>>>,
    gen_cell: Rc<RefCell<u64>>,
}

impl ThumbLoader {
    pub fn new() -> Self {
        let (req_tx, req_rx): (Sender<ThumbRequest>, Receiver<ThumbRequest>) = mpsc::channel();
        let (res_tx, res_rx): (Sender<ThumbResult>, Receiver<ThumbResult>) = mpsc::channel();

        thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let Ok(meta) = fs::metadata(&req.path) else {
                    continue;
                };
                if meta.len() == 0 || meta.len() > MAX_INLINE_IMAGE_BYTES {
                    continue;
                }
                if let Ok(bytes) = fs::read(&req.path) {
                    let _ = res_tx.send(ThumbResult {
                        gen: req.gen,
                        path: req.path,
                        bytes,
                    });
                }
            }
        });

        let pending: Rc<RefCell<HashMap<PathBuf, Vec<Picture>>>> = Rc::new(RefCell::new(HashMap::new()));
        let pend_clone = pending.clone();
        let gen_cell = Rc::new(RefCell::new(0u64));
        let gen_read = gen_cell.clone();

        glib::timeout_add_local(Duration::from_millis(40), move || {
            let mut processed = 0;
            while processed < 8 {
                match res_rx.try_recv() {
                    Ok(item) => {
                        processed += 1;
                        if item.gen != *gen_read.borrow() {
                            continue;
                        }
                        if let Some(pics) = pend_clone.borrow_mut().remove(&item.path) {
                            let gb = glib::Bytes::from_owned(item.bytes);
                            if let Ok(tex) = gdk::Texture::from_bytes(&gb) {
                                for pic in pics {
                                    pic.set_paintable(Some(&tex));
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            glib::ControlFlow::Continue
        });

        Self {
            tx: req_tx,
            pending,
            gen_cell,
        }
    }

    pub fn next_generation(&self) {
        let mut g = self.gen_cell.borrow_mut();
        *g = g.wrapping_add(1);
        self.pending.borrow_mut().clear();
    }

    pub fn request(&self, path: PathBuf, pic: Picture) {
        let gen = *self.gen_cell.borrow();
        let mut map = self.pending.borrow_mut();
        let already = map.contains_key(&path);
        map.entry(path.clone()).or_default().push(pic);
        if !already {
            let _ = self.tx.send(ThumbRequest { gen, path });
        }
    }
}

impl Default for ThumbLoader {
    fn default() -> Self {
        Self::new()
    }
}
