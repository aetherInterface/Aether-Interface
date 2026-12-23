use super::{data, wake, Entry, PathBuf, Sort, HWND};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};

type Key = (PathBuf, Option<PathBuf>);
type Request = (u64, Option<PathBuf>, Option<PathBuf>);
type Response = (u64, Option<Vec<Entry>>, Vec<Entry>);

pub(super) struct Columns {
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Response>,
    generation: Arc<AtomicU64>,
    key: Option<Key>,
    parent_loaded: bool,
    pub parent: Vec<Entry>,
    pub child: Vec<Entry>,
    pub parent_scroll: usize,
    pub child_scroll: usize,
}

impl Columns {
    pub fn new(hwnd: HWND) -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (results, rx) = mpsc::channel::<Response>();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        let raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            while let Ok(mut request) = requests.recv() {
                while let Ok(next) = requests.try_recv() {
                    request = next;
                }
                let (id, parent, child) = request;
                if current.load(Ordering::Relaxed) != id {
                    continue;
                }
                let read = |p: Option<PathBuf>| {
                    p.and_then(|p| data::read_folder(&p).ok())
                        .unwrap_or_default()
                };
                let parent = parent.map(|p| data::read_folder(&p).unwrap_or_default());
                if current.load(Ordering::Relaxed) != id {
                    continue;
                }
                let child = read(child);
                if results.send((id, parent, child)).is_err() {
                    break;
                }
                wake(raw);
            }
        });
        Self {
            tx,
            rx,
            generation,
            key: None,
            parent_loaded: false,
            parent: Vec::new(),
            child: Vec::new(),
            parent_scroll: 0,
            child_scroll: 0,
        }
    }
    pub fn request(&mut self, path: PathBuf, child: Option<PathBuf>) {
        let key = (path.clone(), child.clone());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let changed_path = self.key.as_ref().map(|k| &k.0) != Some(&path);
        let parent = if changed_path || !self.parent_loaded {
            path.parent().map(|p| p.to_path_buf())
        } else {
            None
        };
        if changed_path {
            self.parent_loaded = path.parent().is_none();
            self.parent.clear();
            self.parent_scroll = 0;
        }
        self.child.clear();
        self.child_scroll = 0;
        self.key = Some(key);
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send((id, parent, child));
    }
    pub fn poll(&mut self, sort: Sort, _hidden: bool) -> bool {
        let mut changed = false;
        while let Ok((id, parent, mut child)) = self.rx.try_recv() {
            if id != self.generation.load(Ordering::Relaxed) {
                continue;
            }
            if let Some(mut parent) = parent {
                data::sort_entries(&mut parent, sort);
                self.parent = parent;
                self.parent_loaded = true;
            }
            data::sort_entries(&mut child, sort);
            self.child = child;
            changed = true;
        }
        changed
    }
    pub fn sort(&mut self, sort: Sort) {
        data::sort_entries(&mut self.parent, sort);
        data::sort_entries(&mut self.child, sort);
    }
    pub fn invalidate(&mut self) {
        self.key = None;
        self.parent_loaded = false;
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}
