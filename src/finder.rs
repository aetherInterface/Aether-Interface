//! Aether's folder browser. Windows shell dialogs and external applications remain native.
pub mod association;
mod clipboard;
mod columns;
mod data;
mod input;
mod ipc;
mod render;

use data::{Entry, Sort};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1RenderTarget, D2D1_ROUNDED_RECT};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Profile, FOLDERID_Videos,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{tr, Language};
use crate::gfx::{
    draw_text_center, draw_text_left, draw_text_right, rgba, solid_brush, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shared::AppAction;
use crate::shell::{get_cursor_monitor_rect, get_dpi_scale, known_folder};

const CLASS: &str = "AetherFinderWindow";
const WAKE: u32 = WM_APP + 55;
pub const OPEN_REQUEST: u32 = WM_APP + 54;
pub const ASSOCIATION_STATE: u32 = WM_APP + 56;
const SIDEBAR: f32 = 204.0;
const CONTENT_TOP: f32 = 120.0;
const FOOTER: f32 = 43.0;
const ROW: f32 = 31.0;
const TILE_W: f32 = 112.0;
const TILE_H: f32 = 105.0;

type OpenRequest = (PathBuf, Option<PathBuf>);
static OPEN_QUEUE: OnceLock<Mutex<Vec<OpenRequest>>> = OnceLock::new();
pub use ipc::{accept_copydata, find_host, send_to_host, STANDALONE_HOST};

pub fn notify_association_state(enabled: bool) {
    association::set_active(enabled);
    if enabled {
        crate::finder_agent::ensure_running();
    } else {
        crate::finder_agent::stop();
    }
    if let Some(host) = find_host() {
        unsafe {
            let _ = PostMessageW(host, ASSOCIATION_STATE, WPARAM(enabled as usize), LPARAM(0));
        }
    }
}

/// Queue requests through the host window, including requests made by background threads.
pub fn request_open(path: PathBuf, selected: Option<PathBuf>) -> bool {
    let Some(host) = find_host() else {
        return false;
    };
    if !ipc::is_own_host(host) {
        return send_to_host(host, &path, selected.as_deref());
    }
    enqueue(host, path, selected)
}

fn enqueue(host: HWND, path: PathBuf, selected: Option<PathBuf>) -> bool {
    let mut queue = OPEN_QUEUE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    queue.push((path, selected));
    if unsafe { PostMessageW(host, OPEN_REQUEST, WPARAM(0), LPARAM(0)).is_ok() } {
        true
    } else {
        queue.pop();
        false
    }
}

pub fn take_requests() -> Vec<OpenRequest> {
    OPEN_QUEUE
        .get()
        .map(|q| std::mem::take(&mut *q.lock().unwrap_or_else(|e| e.into_inner())))
        .unwrap_or_default()
}

pub fn home() -> PathBuf {
    known_folder(&FOLDERID_Profile)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}

#[derive(Clone)]
struct Tab {
    path: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
}
impl Tab {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
    fn visit(&mut self, path: PathBuf) {
        if self.path != path {
            self.back.push(std::mem::replace(&mut self.path, path));
            self.forward.clear();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Icons,
    List,
    Columns,
    Gallery,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Address,
    Search,
    NewFolder,
    Rename,
}
#[derive(Clone, Copy)]
enum Hit {
    Close,
    Minimize,
    Zoom,
    Back,
    Forward,
    Parent,
    Icons,
    List,
    Columns,
    Gallery,
    Sort,
    Search,
    Address,
    Sidebar(usize),
    Tab(usize),
    NewTab,
    CloseTab,
    Entry(usize),
    ParentEntry(usize),
    ChildEntry(usize),
    Crumb(usize),
    Empty,
    Menu(usize),
    EditAccept,
    EditCancel,
    DismissMessage,
}
#[derive(Clone, Copy)]
enum MenuAction {
    Open,
    Preview,
    Rename,
    Copy,
    Cut,
    Paste,
    CopyPath,
    NewFolder,
    Trash,
    Hidden,
    SortName,
    SortModified,
    SortSize,
    AddFavorite,
    RemoveFavorite(usize),
}
type MenuItems = Vec<(&'static str, &'static str, MenuAction)>;
#[derive(Clone)]
struct Place {
    es: &'static str,
    en: &'static str,
    path: PathBuf,
    symbol: &'static str,
}
enum ResultMessage {
    Folder(u64, Result<Vec<Entry>, String>),
    Thumbnail(u64, PathBuf, Option<data::Thumbnail>),
    Operation(Result<(), String>),
}
enum Operation {
    Create(PathBuf),
    Rename(PathBuf, PathBuf),
    Transfer(Vec<PathBuf>, PathBuf, bool),
    Trash(Vec<PathBuf>),
}

pub struct FinderWindow {
    hwnd: HWND,
    surface: Option<DCompSurface>,
    visible: bool,
    dirty: bool,
    tabs: Vec<Tab>,
    tab: usize,
    places: Vec<Place>,
    entries: Vec<Entry>,
    indices: Vec<usize>,
    selected: Option<usize>,
    selection: HashSet<usize>,
    selection_anchor: Option<usize>,
    select_path: Option<PathBuf>,
    view: View,
    sort: Sort,
    show_hidden: bool,
    scroll: usize,
    columns: usize,
    viewport_rows: usize,
    sidebar_scroll: usize,
    traffic_hover: bool,
    edit: Option<(Edit, String)>,
    edit_select_all: bool,
    edit_cursor: usize,
    pending_surrogate: Option<u16>,
    search: String,
    menu: Option<(f32, f32, MenuItems)>,
    confirm_trash: Option<Vec<PathBuf>>,
    hits: Vec<(D2D_RECT_F, Hit)>,
    crumbs: Vec<PathBuf>,
    generation: u64,
    loading: bool,
    busy: bool,
    message: Option<String>,
    requests: mpsc::Sender<(u64, PathBuf)>,
    results_tx: mpsc::Sender<ResultMessage>,
    results: mpsc::Receiver<ResultMessage>,
    thumbnails_tx: mpsc::Sender<(u64, PathBuf)>,
    thumbnail_pending: HashSet<PathBuf>,
    thumbnail_pixels: HashMap<PathBuf, Option<data::Thumbnail>>,
    thumbnail_bitmaps: HashMap<PathBuf, Option<ID2D1Bitmap>>,
    thumbnail_generation: Arc<AtomicU64>,
    column_data: columns::Columns,
}

fn wake(raw: isize) {
    unsafe {
        let _ = PostMessageW(HWND(raw as *mut _), WAKE, WPARAM(0), LPARAM(0));
    }
}

impl FinderWindow {
    pub fn is_visible(&self) -> bool {
        self.visible
    }
    pub fn is_dirty(&self) -> bool {
        self.visible && self.dirty
    }
    pub fn is_busy(&self) -> bool {
        self.busy
    }
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = wide(CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(input::wnd_proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let mon = get_cursor_monitor_rect();
            let width = (mon.right - mon.left - 60).clamp(480, 980);
            let height = (mon.bottom - mon.top - 80).clamp(340, 650);
            let title = wide("Aether Finder");
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_APPWINDOW,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
                mon.left + (mon.right - mon.left - width) / 2,
                mon.top + (mon.bottom - mon.top - height) / 2,
                width,
                height,
                None,
                None,
                instance,
                None,
            )?;
            use windows::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &DWMWCP_ROUND as *const _ as *const _,
                std::mem::size_of_val(&DWMWCP_ROUND) as u32,
            );
            // Force immediate WM_NCCALCSIZE(TRUE) so WS_THICKFRAME non-client insets become 0
            // BEFORE the very first layered render (fixes shrink-on-click bug!).
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let raw = hwnd.0 as isize;
            let (requests, incoming) = mpsc::channel::<(u64, PathBuf)>();
            let (results_tx, results) = mpsc::channel();
            let tx = results_tx.clone();
            std::thread::spawn(move || {
                while let Ok(mut request) = incoming.recv() {
                    while let Ok(next) = incoming.try_recv() {
                        request = next;
                    }
                    let (generation, path) = request;
                    if tx
                        .send(ResultMessage::Folder(generation, data::read_folder(&path)))
                        .is_err()
                    {
                        break;
                    }
                    wake(raw);
                }
            });
            let (thumbnails_tx, thumbnail_rx) = mpsc::channel::<(u64, PathBuf)>();
            let thumbnail_generation = Arc::new(AtomicU64::new(0));
            let current = thumbnail_generation.clone();
            let tx = results_tx.clone();
            std::thread::spawn(move || {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                let factory = data::thumbnail_factory();
                while let Ok((generation, path)) = thumbnail_rx.recv() {
                    if generation != current.load(Ordering::Relaxed) {
                        continue;
                    }
                    let image = factory.as_ref().and_then(|f| data::thumbnail(f, &path));
                    if tx
                        .send(ResultMessage::Thumbnail(generation, path, image))
                        .is_err()
                    {
                        break;
                    }
                    wake(raw);
                }
                drop(factory);
                if com {
                    CoUninitialize();
                }
            });
            let mut places = Vec::new();
            for (id, es, en, symbol) in [
                (FOLDERID_Profile, "Inicio", "Home", "H"),
                (FOLDERID_Desktop, "Escritorio", "Desktop", "D"),
                (FOLDERID_Documents, "Documentos", "Documents", "F"),
                (FOLDERID_Downloads, "Descargas", "Downloads", "↓"),
                (FOLDERID_Pictures, "Imágenes", "Pictures", "P"),
                (FOLDERID_Music, "Música", "Music", "♫"),
                (FOLDERID_Videos, "Vídeos", "Videos", "▶"),
            ] {
                if let Some(path) = known_folder(&id) {
                    places.push(Place {
                        es,
                        en,
                        path,
                        symbol,
                    });
                }
            }
            let favorites_file = crate::config::app_data_dir().join("finder-favorites.json");
            let favorites: Vec<PathBuf> = std::fs::read(favorites_file)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            for path in favorites.into_iter().filter(|p| p.is_absolute()) {
                if !places.iter().any(|p| p.path == path) {
                    places.push(Place {
                        es: "Favorito",
                        en: "Favorite",
                        path,
                        symbol: "★",
                    });
                }
            }
            let drives = GetLogicalDrives();
            for i in 0..26 {
                if drives & (1 << i) != 0 {
                    let path = PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char));
                    places.push(Place {
                        es: "Disco",
                        en: "Disk",
                        path,
                        symbol: "▣",
                    });
                }
            }
            Ok(Self {
                hwnd,
                surface: None,
                visible: false,
                dirty: true,
                tabs: vec![Tab::new(home())],
                tab: 0,
                places,
                entries: Vec::new(),
                indices: Vec::new(),
                selected: None,
                selection: HashSet::new(),
                selection_anchor: None,
                select_path: None,
                view: View::Icons,
                sort: Sort::Name,
                show_hidden: false,
                scroll: 0,
                columns: 1,
                viewport_rows: 1,
                sidebar_scroll: 0,
                traffic_hover: false,
                edit: None,
                edit_select_all: false,
                edit_cursor: 0,
                pending_surrogate: None,
                search: String::new(),
                menu: None,
                confirm_trash: None,
                hits: Vec::new(),
                crumbs: Vec::new(),
                generation: 0,
                loading: false,
                busy: false,
                message: None,
                requests,
                results_tx,
                results,
                thumbnails_tx,
                thumbnail_pending: HashSet::new(),
                thumbnail_pixels: HashMap::new(),
                thumbnail_bitmaps: HashMap::new(),
                thumbnail_generation,
                column_data: columns::Columns::new(hwnd),
            })
        }
    }

    fn path(&self) -> &Path {
        &self.tabs[self.tab].path
    }
    fn entry(&self) -> Option<&Entry> {
        self.selected
            .and_then(|i| self.indices.get(i))
            .and_then(|i| self.entries.get(*i))
    }
    fn reload(&mut self) {
        self.column_data.invalidate();
        self.generation = self.generation.wrapping_add(1);
        self.thumbnail_generation
            .store(self.generation, Ordering::Relaxed);
        self.thumbnail_pending.clear();
        self.thumbnail_pixels.clear();
        self.thumbnail_bitmaps.clear();
        self.loading = true;
        self.message = None;
        self.dirty = true;
        let _ = self
            .requests
            .send((self.generation, self.path().to_path_buf()));
        self.schedule_columns();
    }
    fn schedule_columns(&mut self) {
        if self.view != View::Columns {
            return;
        }
        let path = self.path().to_path_buf();
        let child = self.entry().filter(|e| e.directory).map(|e| e.path.clone());
        self.column_data.request(path, child);
    }
    fn rebuild(&mut self) {
        data::sort_entries(&mut self.entries, self.sort);
        self.column_data.sort(self.sort);
        let query = self.search.to_lowercase();
        self.indices = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (self.show_hidden || !e.hidden)
                    && (query.is_empty() || e.name.to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();
        self.selected = self.select_path.as_ref().and_then(|p| {
            self.indices
                .iter()
                .position(|i| self.entries[*i].path == *p)
        });
        if self.selected.is_none() && self.view == View::Gallery && !self.indices.is_empty() {
            self.selected = Some(0);
            self.select_path = self.entries.get(self.indices[0]).map(|e| e.path.clone());
        }
        self.selection = self.selected.into_iter().collect();
        self.selection_anchor = self.selected;
        self.schedule_columns();
        self.dirty = true;
    }
    fn selected_paths(&self) -> Vec<PathBuf> {
        let mut indices: Vec<_> = self.selection.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|i| self.indices.get(i))
            .filter_map(|i| self.entries.get(*i))
            .map(|e| e.path.clone())
            .collect()
    }
    fn navigate(&mut self, path: PathBuf) {
        self.tabs[self.tab].visit(path);
        self.search.clear();
        self.edit = None;
        self.menu = None;
        self.confirm_trash = None;
        self.entries.clear();
        self.indices.clear();
        self.selected = None;
        self.selection.clear();
        self.selection_anchor = None;
        self.select_path = None;
        self.scroll = 0;
        self.reload();
    }
    pub fn open(&mut self, path: PathBuf, selected: Option<PathBuf>) {
        self.select_path = selected;
        self.tabs[self.tab].visit(path);
        self.search.clear();
        self.edit = None;
        self.menu = None;
        self.confirm_trash = None;
        self.entries.clear();
        self.indices.clear();
        self.selected = None;
        self.scroll = 0;
        self.visible = true;
        self.reload();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
            let _ = SetWindowPos(
                self.hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(
                self.hwnd,
                if IsIconic(self.hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
    }
    fn close(&mut self) {
        self.visible = false;
        self.surface = None;
        self.menu = None;
        self.edit = None;
        self.thumbnail_bitmaps.clear();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    fn poll(&mut self) {
        if self.column_data.poll(self.sort, self.show_hidden) {
            let path = self.path();
            if let Some(i) = self
                .column_data
                .parent
                .iter()
                .filter(|e| self.show_hidden || !e.hidden)
                .position(|e| e.path == path)
            {
                if i < self.column_data.parent_scroll
                    || i >= self.column_data.parent_scroll + self.viewport_rows
                {
                    self.column_data.parent_scroll = i.saturating_sub(self.viewport_rows / 2);
                }
            }
            self.dirty = true;
        }
        while let Ok(result) = self.results.try_recv() {
            match result {
                ResultMessage::Folder(g, result) if g == self.generation => {
                    self.loading = false;
                    match result {
                        Ok(entries) => {
                            self.entries = entries;
                            self.rebuild();
                        }
                        Err(e) => {
                            self.entries.clear();
                            self.indices.clear();
                            self.message = Some(e);
                        }
                    }
                    self.dirty = true;
                }
                ResultMessage::Folder(_, _) => {}
                ResultMessage::Thumbnail(g, path, image) if g == self.generation => {
                    self.thumbnail_pending.remove(&path);
                    self.thumbnail_pixels.insert(path, image);
                    self.dirty = true;
                }
                ResultMessage::Thumbnail(_, _, _) => {}
                ResultMessage::Operation(result) => {
                    self.busy = false;
                    let error = result.err();
                    self.reload();
                    self.message = error;
                }
            }
        }
    }
    fn request_thumbnail(&mut self, entry: &Entry) {
        if entry.directory || !data::supports_thumbnail(&entry.path) {
            return;
        }
        let path = &entry.path;
        if self.thumbnail_pixels.contains_key(path) || self.thumbnail_pending.contains(path) {
            return;
        }
        if self.thumbnail_pending.len() >= 96 {
            return;
        }
        if self.thumbnail_pixels.len() >= 128 {
            self.thumbnail_pixels.clear();
            self.thumbnail_bitmaps.clear();
        }
        if self
            .thumbnails_tx
            .send((self.generation, path.clone()))
            .is_ok()
        {
            self.thumbnail_pending.insert(path.clone());
        }
    }
    fn operate(&mut self, operation: Operation) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.dirty = true;
        let tx = self.results_tx.clone();
        let raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
            let result = match operation {
                Operation::Create(path) => std::fs::create_dir(path).map_err(|e| e.to_string()),
                Operation::Rename(from, to) => data::rename(&from, &to),
                Operation::Transfer(paths, dest, cut) => data::transfer(&paths, &dest, cut),
                Operation::Trash(paths) => {
                    if paths.iter().all(|path| {
                        crate::shell::delete_path_to_recycle_bin_sync(&path.to_string_lossy())
                    }) {
                        Ok(())
                    } else {
                        Err("Windows no pudo mover todos los elementos a la papelera.".into())
                    }
                }
            };
            if com {
                unsafe {
                    CoUninitialize();
                }
            }
            let _ = tx.send(ResultMessage::Operation(result));
            wake(raw);
        });
    }
    fn history(&mut self, forward: bool) {
        let tab = &mut self.tabs[self.tab];
        let next = if forward {
            tab.forward.pop()
        } else {
            tab.back.pop()
        };
        if let Some(path) = next {
            let old = std::mem::replace(&mut tab.path, path);
            if forward {
                tab.back.push(old);
            } else {
                tab.forward.push(old);
            }
            self.search.clear();
            self.edit = None;
            self.menu = None;
            self.scroll = 0;
            self.entries.clear();
            self.indices.clear();
            self.selected = None;
            self.select_path = None;
            self.reload();
        }
    }
    fn parent(&mut self) {
        if let Some(parent) = self.path().parent().map(Path::to_path_buf) {
            self.navigate(parent);
        }
    }
    fn open_selected(&mut self) {
        if let Some(entry) = self.entry().cloned() {
            if entry.directory {
                self.navigate(entry.path);
            } else {
                crate::shell::launch_path(&entry.path.to_string_lossy(), "");
            }
        }
    }
    fn start_edit(&mut self, mode: Edit) {
        if mode == Edit::Rename && self.selection.len() > 1 {
            return;
        }
        let value = match mode {
            Edit::Address => self.path().to_string_lossy().into_owned(),
            Edit::Search => self.search.clone(),
            Edit::NewFolder => String::new(),
            Edit::Rename => match self.entry() {
                Some(e) => e.name.clone(),
                None => return,
            },
        };
        self.menu = None;
        self.edit_cursor = value.chars().count();
        self.pending_surrogate = None;
        self.edit = Some((mode, value));
        self.edit_select_all = true;
        self.dirty = true;
    }
    fn accept_edit(&mut self) {
        let Some((mode, value)) = self.edit.take() else {
            return;
        };
        self.dirty = true;
        match mode {
            Edit::Address => {
                let expanded = if value == "~" {
                    home()
                } else if let Some(rest) = value.strip_prefix("~\\") {
                    home().join(rest)
                } else {
                    PathBuf::from(value.trim().trim_matches('"'))
                };
                if expanded.is_absolute() {
                    self.navigate(expanded);
                } else {
                    self.message = Some("Introduce una ruta absoluta.".into());
                }
            }
            Edit::Search => {
                self.search = value;
                self.scroll = 0;
                self.select_path = None;
                self.rebuild();
            }
            Edit::NewFolder | Edit::Rename => {
                if !data::valid_name(&value) {
                    self.message = Some("Nombre de archivo no válido.".into());
                    return;
                }
                let target = self.path().join(value);
                self.select_path = Some(target.clone());
                if mode == Edit::NewFolder {
                    self.operate(Operation::Create(target));
                } else if let Some(entry) = self.entry() {
                    if entry.path != target {
                        self.operate(Operation::Rename(entry.path.clone(), target));
                    }
                }
            }
        }
    }
    fn menu_action(&mut self, action: MenuAction, actions: &mut Vec<AppAction>) {
        match action {
            MenuAction::Open => self.open_selected(),
            MenuAction::Preview => {
                if let Some(e) = self.entry() {
                    actions.push(AppAction::OpenQuickLook(
                        e.path.to_string_lossy().into_owned(),
                    ));
                }
            }
            MenuAction::Rename => self.start_edit(Edit::Rename),
            MenuAction::Copy | MenuAction::Cut => {
                let paths = self.selected_paths();
                if !paths.is_empty()
                    && !clipboard::write(self.hwnd, &paths, matches!(action, MenuAction::Cut))
                {
                    self.message = Some("No se pudo acceder al portapapeles.".into());
                }
            }
            MenuAction::Paste => {
                if let Some((paths, cut)) = clipboard::read(self.hwnd) {
                    let dest = self.path().to_path_buf();
                    self.operate(Operation::Transfer(paths, dest, cut));
                }
            }
            MenuAction::CopyPath => {
                let path = self
                    .entry()
                    .map(|e| e.path.as_path())
                    .unwrap_or(self.path());
                crate::shell::copy_text_to_clipboard(&path.to_string_lossy());
            }
            MenuAction::NewFolder => self.start_edit(Edit::NewFolder),
            MenuAction::Trash => {
                let paths = self.selected_paths();
                if !paths.is_empty() {
                    self.confirm_trash = Some(paths);
                }
            }
            MenuAction::Hidden => {
                self.show_hidden = !self.show_hidden;
                self.select_path = None;
                self.scroll = 0;
                self.rebuild();
            }
            MenuAction::SortName | MenuAction::SortModified | MenuAction::SortSize => {
                self.sort = match action {
                    MenuAction::SortName => Sort::Name,
                    MenuAction::SortModified => Sort::Modified,
                    _ => Sort::Size,
                };
                self.scroll = 0;
                self.rebuild();
            }
            MenuAction::AddFavorite => {
                let path = self
                    .entry()
                    .filter(|e| e.directory)
                    .map(|e| e.path.clone())
                    .unwrap_or_else(|| self.path().to_path_buf());
                if !self.places.iter().any(|p| p.path == path) {
                    let at = self
                        .places
                        .iter()
                        .position(|p| p.symbol == "▣")
                        .unwrap_or(self.places.len());
                    self.places.insert(
                        at,
                        Place {
                            es: "Favorito",
                            en: "Favorite",
                            path,
                            symbol: "★",
                        },
                    );
                    self.save_favorites();
                }
            }
            MenuAction::RemoveFavorite(i) => {
                if self.places.get(i).is_some_and(|p| p.symbol == "★") {
                    self.places.remove(i);
                    self.save_favorites();
                }
            }
        }
        self.dirty = true;
    }
    fn save_favorites(&mut self) {
        let paths: Vec<_> = self
            .places
            .iter()
            .filter(|p| p.symbol == "★")
            .map(|p| &p.path)
            .collect();
        let path = crate::config::app_data_dir().join("finder-favorites.json");
        let temp = path.with_extension("tmp");
        let saved = serde_json::to_vec_pretty(&paths)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                std::fs::write(&temp, bytes)
                    .and_then(|_| std::fs::rename(&temp, &path))
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = saved {
            self.message = Some(e);
        }
    }
    fn context(&mut self, x: f32, y: f32) {
        let mut items = Vec::new();
        if self.selection.len() > 1 {
            items.extend([
                ("Copiar", "Copy", MenuAction::Copy),
                ("Cortar", "Cut", MenuAction::Cut),
                ("Mover a papelera…", "Move to Trash…", MenuAction::Trash),
            ]);
        } else if self.entry().is_some() {
            items.extend([
                ("Abrir", "Open", MenuAction::Open),
                ("Vista rápida", "Quick Look", MenuAction::Preview),
                ("Renombrar", "Rename", MenuAction::Rename),
                ("Copiar", "Copy", MenuAction::Copy),
                ("Cortar", "Cut", MenuAction::Cut),
                ("Copiar ruta", "Copy path", MenuAction::CopyPath),
                ("Mover a papelera…", "Move to Trash…", MenuAction::Trash),
            ]);
            if self.entry().is_some_and(|e| e.directory) {
                items.push((
                    "Añadir a favoritos",
                    "Add to Favorites",
                    MenuAction::AddFavorite,
                ));
            }
        } else {
            items.push(("Nueva carpeta…", "New folder…", MenuAction::NewFolder));
            if clipboard::has_files() {
                items.push(("Pegar", "Paste", MenuAction::Paste));
            }
            items.push(("Copiar ruta", "Copy path", MenuAction::CopyPath));
            items.push((
                "Mostrar u ocultar archivos ocultos",
                "Toggle hidden files",
                MenuAction::Hidden,
            ));
            items.push((
                "Añadir carpeta a favoritos",
                "Add Folder to Favorites",
                MenuAction::AddFavorite,
            ));
        }
        self.menu = Some((x, y, items));
        self.dirty = true;
    }
    fn sort_menu(&mut self) {
        self.menu = Some((
            SIDEBAR + 252.0,
            76.0,
            vec![
                ("Ordenar por nombre", "Sort by Name", MenuAction::SortName),
                (
                    "Ordenar por fecha",
                    "Sort by Date",
                    MenuAction::SortModified,
                ),
                ("Ordenar por tamaño", "Sort by Size", MenuAction::SortSize),
            ],
        ));
        self.dirty = true;
    }
}
