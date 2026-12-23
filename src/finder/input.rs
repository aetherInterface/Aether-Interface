use super::render::contains;
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
const MOUSE_LEAVE: u32 = 0x02A3;

fn down(key: u16) -> bool {
    unsafe { (GetAsyncKeyState(key as i32) as u16 & 0x8000) != 0 }
}

impl FinderWindow {
    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .find(|(r, _)| contains(*r, x, y))
            .map(|(_, h)| *h)
    }
    fn choose(&mut self, i: usize) {
        self.selected = Some(i);
        self.selection.clear();
        self.selection.insert(i);
        self.selection_anchor = Some(i);
        self.select_path = self.entry().map(|e| e.path.clone());
        self.schedule_columns();
        self.dirty = true;
    }
    fn choose_mouse(&mut self, i: usize) {
        if down(VK_SHIFT.0) {
            let anchor = self.selection_anchor.unwrap_or(i);
            self.selection = (anchor.min(i)..=anchor.max(i)).collect();
            self.selected = Some(i);
        } else if down(VK_CONTROL.0) {
            if !self.selection.remove(&i) {
                self.selection.insert(i);
            }
            self.selected = if self.selection.contains(&i) {
                Some(i)
            } else {
                self.selection.iter().copied().min()
            };
            self.selection_anchor = self.selected;
        } else {
            self.choose(i);
            return;
        }
        self.select_path = self.entry().map(|e| e.path.clone());
        self.schedule_columns();
        self.dirty = true;
    }
    fn keep_visible(&mut self) {
        let Some(i) = self.selected else { return };
        let row = i / self.columns.max(1);
        if row < self.scroll {
            self.scroll = row;
        } else if row >= self.scroll + self.viewport_rows {
            self.scroll = row + 1 - self.viewport_rows;
        }
    }
    fn step(&mut self, amount: isize) {
        if self.indices.is_empty() {
            return;
        }
        let i = self
            .selected
            .map(|i| (i as isize + amount).clamp(0, self.indices.len() as isize - 1) as usize)
            .unwrap_or(0);
        self.choose(i);
        self.keep_visible();
    }
    fn change_tab(&mut self, i: usize) {
        if i >= self.tabs.len() || i == self.tab {
            return;
        }
        self.tab = i;
        self.entries.clear();
        self.indices.clear();
        self.selected = None;
        self.select_path = None;
        self.search.clear();
        self.scroll = 0;
        self.edit = None;
        self.menu = None;
        self.reload();
    }
    fn new_tab(&mut self) {
        if self.tabs.len() >= 12 {
            return;
        }
        self.tabs.push(Tab::new(self.path().to_path_buf()));
        self.change_tab(self.tabs.len() - 1);
    }
    fn close_tab(&mut self) {
        if self.tabs.len() == 1 {
            self.close();
            return;
        }
        self.tabs.remove(self.tab);
        self.tab = self.tab.min(self.tabs.len() - 1);
        self.entries.clear();
        self.indices.clear();
        self.selected = None;
        self.select_path = None;
        self.search.clear();
        self.scroll = 0;
        self.reload();
    }
    fn click(&mut self, hit: Hit, actions: &mut Vec<AppAction>) {
        match hit {
            Hit::Close => self.close(),
            Hit::Minimize => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Zoom => unsafe {
                let _ = ShowWindow(
                    self.hwnd,
                    if IsZoomed(self.hwnd).as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    },
                );
                self.dirty = true;
            },
            Hit::Back => self.history(false),
            Hit::Forward => self.history(true),
            Hit::Parent => self.parent(),
            Hit::Icons | Hit::List | Hit::Columns | Hit::Gallery => {
                self.view = match hit {
                    Hit::Icons => View::Icons,
                    Hit::List => View::List,
                    Hit::Columns => View::Columns,
                    _ => View::Gallery,
                };
                self.scroll = 0;
                self.schedule_columns();
                if self.view == View::Gallery && self.selected.is_none() && !self.indices.is_empty()
                {
                    self.choose(0);
                }
            }
            Hit::Sort => {
                self.sort_menu();
            }
            Hit::Search => self.start_edit(Edit::Search),
            Hit::Address => self.start_edit(Edit::Address),
            Hit::Sidebar(i) => {
                if let Some(p) = self.places.get(i) {
                    self.navigate(p.path.clone());
                }
            }
            Hit::Tab(i) => self.change_tab(i),
            Hit::NewTab => self.new_tab(),
            Hit::CloseTab => self.close_tab(),
            Hit::Entry(i) => self.choose_mouse(i),
            Hit::ParentEntry(i) => {
                if let Some(e) = self.column_data.parent.get(i).cloned() {
                    if e.directory {
                        self.navigate(e.path);
                    } else if let Some(parent) = self.path().parent().map(|p| p.to_path_buf()) {
                        self.navigate(parent);
                        self.select_path = Some(e.path);
                    }
                }
            }
            Hit::ChildEntry(i) => {
                let child = self.entry().filter(|e| e.directory).map(|e| e.path.clone());
                if let (Some(folder), Some(e)) = (child, self.column_data.child.get(i).cloned()) {
                    self.navigate(folder);
                    self.select_path = Some(e.path);
                }
            }
            Hit::Crumb(i) => {
                if let Some(p) = self.crumbs.get(i) {
                    self.navigate(p.clone());
                }
            }
            Hit::Empty => {
                self.selected = None;
                self.select_path = None;
                self.selection.clear();
                self.selection_anchor = None;
            }
            Hit::Menu(i) => {
                let action = self
                    .menu
                    .take()
                    .and_then(|(_, _, items)| items.get(i).map(|v| v.2));
                if let Some(action) = action {
                    self.menu_action(action, actions);
                }
            }
            Hit::EditAccept => {
                if let Some(path) = self.confirm_trash.take() {
                    self.operate(Operation::Trash(path));
                } else {
                    self.accept_edit();
                }
            }
            Hit::EditCancel => {
                self.edit = None;
                self.confirm_trash = None;
            }
            Hit::DismissMessage => self.message = None,
        }
        self.dirty = true;
    }
    fn edit_insert(&mut self, text: &str) {
        let Some((_, value)) = self.edit.as_mut() else {
            return;
        };
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if self.edit_select_all {
            value.clear();
            self.edit_cursor = 0;
            self.edit_select_all = false;
        }
        let mut chars: Vec<char> = value.chars().collect();
        let pos = self.edit_cursor.min(chars.len());
        let insert: Vec<char> = text.chars().collect();
        self.edit_cursor = pos + insert.len();
        chars.splice(pos..pos, insert);
        *value = chars.into_iter().collect();
        self.dirty = true;
    }
    fn edit_key(&mut self, key: u16, ctrl: bool) {
        if ctrl && key == b'A' as u16 {
            self.edit_select_all = true;
            self.dirty = true;
            return;
        }
        if ctrl && key == b'C' as u16 {
            if self.edit_select_all {
                if let Some((_, v)) = &self.edit {
                    crate::shell::copy_text_to_clipboard(v);
                }
            }
            return;
        }
        if ctrl && key == b'V' as u16 {
            if let Some(s) = crate::shell::read_clipboard_text() {
                self.edit_insert(&s);
            }
            return;
        }
        if ctrl && key == b'X' as u16 {
            if self.edit_select_all {
                if let Some((_, v)) = &self.edit {
                    crate::shell::copy_text_to_clipboard(v);
                }
                self.edit_insert("");
            }
            return;
        }
        match key {
            0x1B => {
                self.edit = None;
                self.pending_surrogate = None;
            }
            0x0D => self.accept_edit(),
            0x25 | 0x27 | 0x24 | 0x23 | 0x08 | 0x2E => {
                if let Some((_, value)) = self.edit.as_mut() {
                    let mut chars: Vec<char> = value.chars().collect();
                    if self.edit_select_all {
                        if key == 0x08 || key == 0x2E {
                            chars.clear();
                            self.edit_cursor = 0;
                        } else if key == 0x25 || key == 0x24 {
                            self.edit_cursor = 0;
                        } else {
                            self.edit_cursor = chars.len();
                        }
                        self.edit_select_all = false;
                    } else {
                        self.edit_cursor = self.edit_cursor.min(chars.len());
                        match key {
                            0x25 => self.edit_cursor = self.edit_cursor.saturating_sub(1),
                            0x27 => self.edit_cursor = (self.edit_cursor + 1).min(chars.len()),
                            0x24 => self.edit_cursor = 0,
                            0x23 => self.edit_cursor = chars.len(),
                            0x08 if self.edit_cursor > 0 => {
                                self.edit_cursor -= 1;
                                chars.remove(self.edit_cursor);
                            }
                            0x2E if self.edit_cursor < chars.len() => {
                                chars.remove(self.edit_cursor);
                            }
                            _ => {}
                        }
                    }
                    *value = chars.into_iter().collect();
                }
            }
            _ => {}
        }
        self.dirty = true;
    }
    fn key(&mut self, key: u16, actions: &mut Vec<AppAction>) {
        let ctrl = down(VK_CONTROL.0);
        let alt = down(VK_MENU.0);
        let shift = down(VK_SHIFT.0);
        if alt && key == 0x73 {
            self.close();
            return;
        }
        if self.edit.is_some() {
            self.edit_key(key, ctrl);
            return;
        }
        if self.confirm_trash.is_some() {
            if key == 0x1B {
                self.confirm_trash = None;
            } else if key == 0x0D {
                if let Some(p) = self.confirm_trash.take() {
                    self.operate(Operation::Trash(p));
                }
            }
            self.dirty = true;
            return;
        }
        if self.menu.is_some() && key == 0x1B {
            self.menu = None;
            self.dirty = true;
            return;
        }
        if alt {
            match key {
                0x25 => self.history(false),
                0x27 => self.history(true),
                0x26 => self.parent(),
                _ => {}
            }
        } else if ctrl {
            match key {
                0x4C => self.start_edit(Edit::Address),
                0x41 if !self.indices.is_empty() => {
                    self.selection = (0..self.indices.len()).collect();
                    self.selected = Some(0);
                    self.selection_anchor = Some(0);
                    self.select_path = self.entry().map(|e| e.path.clone());
                }
                0x46 => self.start_edit(Edit::Search),
                0x4E if shift => self.start_edit(Edit::NewFolder),
                0x54 => self.new_tab(),
                0x57 => self.close_tab(),
                0x52 => self.reload(),
                0x48 => self.menu_action(MenuAction::Hidden, actions),
                0x43 if shift => self.menu_action(MenuAction::CopyPath, actions),
                0x43 => self.menu_action(MenuAction::Copy, actions),
                0x58 => self.menu_action(MenuAction::Cut, actions),
                0x56 => self.menu_action(MenuAction::Paste, actions),
                0x09 => {
                    let n = self.tabs.len();
                    self.change_tab((self.tab + if shift { n - 1 } else { 1 }) % n);
                }
                _ => {}
            }
        } else {
            match key {
                0x0D => self.open_selected(),
                0x20 => self.menu_action(MenuAction::Preview, actions),
                0x73 => self.start_edit(Edit::Rename),
                0x2E => self.menu_action(MenuAction::Trash, actions),
                0x74 => self.reload(),
                0x25 if matches!(self.view, View::Icons | View::Gallery) => self.step(-1),
                0x27 if matches!(self.view, View::Icons | View::Gallery) => self.step(1),
                0x25 if self.view == View::Columns => self.parent(),
                0x27 if self.view == View::Columns => self.open_selected(),
                0x26 => self.step(-(self.columns as isize)),
                0x28 => self.step(self.columns as isize),
                0x24 if !self.indices.is_empty() => {
                    self.choose(0);
                    self.keep_visible();
                }
                0x23 if !self.indices.is_empty() => {
                    self.choose(self.indices.len() - 1);
                    self.keep_visible();
                }
                0x1B => {
                    self.menu = None;
                    self.selected = None;
                    self.select_path = None;
                    self.selection.clear();
                    self.selection_anchor = None;
                }
                _ => {}
            }
        }
        self.dirty = true;
    }
    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        actions: &mut Vec<AppAction>,
    ) {
        let dpi = get_dpi_scale(self.hwnd).max(0.5);
        match msg {
            WAKE => {
                self.poll();
                self.dirty = true;
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xffff) as i16 as f32 / dpi;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32 / dpi;
                let hover = (0.0..75.0).contains(&x) && (0.0..38.0).contains(&y);
                if hover != self.traffic_hover {
                    self.traffic_hover = hover;
                    self.dirty = true;
                    if hover {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            ..Default::default()
                        };
                        let _ = unsafe { TrackMouseEvent(&mut track) };
                    }
                }
            }
            MOUSE_LEAVE => {
                self.traffic_hover = false;
                self.dirty = true;
            }
            WM_CLOSE => self.close(),
            WM_SIZE | WM_DPICHANGED => {
                self.dirty = true;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => self.key(wparam.0 as u16, actions),
            WM_CHAR if self.edit.is_some() => {
                let u = wparam.0 as u16;
                if (0xD800..=0xDBFF).contains(&u) {
                    self.pending_surrogate = Some(u);
                } else if (0xDC00..=0xDFFF).contains(&u) {
                    if let Some(hi) = self.pending_surrogate.take() {
                        if let Ok(s) = String::from_utf16(&[hi, u]) {
                            self.edit_insert(&s);
                        }
                    }
                } else {
                    self.pending_surrogate = None;
                    if let Some(c) = char::from_u32(u as u32) {
                        if !c.is_control() && !down(VK_CONTROL.0) {
                            self.edit_insert(&c.to_string());
                        }
                    }
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
                let x = (lparam.0 & 0xffff) as i16 as f32 / dpi;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32 / dpi;
                let hit = self.hit(x, y);
                if msg == WM_RBUTTONUP {
                    if self.edit.is_some() || self.confirm_trash.is_some() {
                        return;
                    }
                    match hit {
                        Some(Hit::Entry(i)) => {
                            if self.selection.contains(&i) {
                                self.selected = Some(i);
                                self.select_path = self.entry().map(|e| e.path.clone());
                            } else {
                                self.choose(i);
                            }
                            self.context(x, y);
                        }
                        Some(Hit::Empty) => {
                            self.selected = None;
                            self.select_path = None;
                            self.selection.clear();
                            self.selection_anchor = None;
                            self.context(x, y);
                        }
                        Some(Hit::Sidebar(i))
                            if self.places.get(i).is_some_and(|p| p.symbol == "★") =>
                        {
                            self.menu = Some((
                                x,
                                y,
                                vec![(
                                    "Quitar de favoritos",
                                    "Remove from Favorites",
                                    MenuAction::RemoveFavorite(i),
                                )],
                            ));
                        }
                        _ => {
                            self.menu = None;
                        }
                    }
                } else if msg == WM_LBUTTONDBLCLK {
                    if let Some(Hit::Entry(i)) = hit {
                        self.choose(i);
                        self.open_selected();
                    }
                } else if let Some(hit) = hit {
                    self.click(hit, actions);
                } else {
                    self.menu = None;
                }
                self.dirty = true;
            }
            WM_MOUSEWHEEL
                if self.edit.is_none() && self.confirm_trash.is_none() && self.menu.is_none() =>
            {
                let delta = ((wparam.0 >> 16) & 0xffff) as i16;
                let mut window = RECT::default();
                if unsafe { GetWindowRect(self.hwnd, &mut window) }.is_ok() {
                    let x = ((lparam.0 & 0xffff) as i16 as i32 - window.left) as f32 / dpi;
                    if x < SIDEBAR {
                        let mut client = RECT::default();
                        let _ = unsafe { GetClientRect(self.hwnd, &mut client) };
                        let visible = ((client.bottom as f32 / dpi - 80.0) / 29.0)
                            .floor()
                            .max(1.0) as usize;
                        let max = (self.places.len() + 2).saturating_sub(visible);
                        self.sidebar_scroll = if delta > 0 {
                            self.sidebar_scroll.saturating_sub(3)
                        } else {
                            (self.sidebar_scroll + 3).min(max)
                        };
                        self.dirty = true;
                        return;
                    }
                    if self.view == View::Columns {
                        let cw = (window.right - window.left) as f32 / dpi;
                        let col = ((x - SIDEBAR) / ((cw - SIDEBAR) / 3.0).max(1.0)) as usize;
                        if col == 0 || col == 2 {
                            let count = if col == 0 {
                                self.column_data
                                    .parent
                                    .iter()
                                    .filter(|e| self.show_hidden || !e.hidden)
                                    .count()
                            } else {
                                self.column_data
                                    .child
                                    .iter()
                                    .filter(|e| self.show_hidden || !e.hidden)
                                    .count()
                            };
                            let scroll = if col == 0 {
                                &mut self.column_data.parent_scroll
                            } else {
                                &mut self.column_data.child_scroll
                            };
                            let max = count.saturating_sub(self.viewport_rows);
                            *scroll = if delta > 0 {
                                scroll.saturating_sub(3)
                            } else {
                                (*scroll + 3).min(max)
                            };
                            self.dirty = true;
                            return;
                        }
                    }
                }
                let rows = if self.view == View::List { 3 } else { 1 };
                let total = self.indices.len().div_ceil(self.columns.max(1));
                let max = total.saturating_sub(self.viewport_rows);
                self.scroll = if delta > 0 {
                    self.scroll.saturating_sub(rows)
                } else {
                    (self.scroll + rows).min(max)
                };
                self.dirty = true;
            }
            _ => {}
        }
        self.schedule_columns();
    }
}

pub(super) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return LRESULT(1);
            }
            let dpi = get_dpi_scale(hwnd).max(0.5);
            let x = (lparam.0 & 0xffff) as i16 as i32 - r.left;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32 - r.top;
            let edge = (6.0 * dpi) as i32;
            let left = x < edge;
            let right = x >= r.right - r.left - edge;
            let top = y < edge;
            let bottom = y >= r.bottom - r.top - edge;
            if !IsZoomed(hwnd).as_bool() {
                let code = match (left, right, top, bottom) {
                    (true, _, true, _) => 13,
                    (_, true, true, _) => 14,
                    (true, _, _, true) => 16,
                    (_, true, _, true) => 17,
                    (true, _, _, _) => 10,
                    (_, true, _, _) => 11,
                    (_, _, true, _) => 12,
                    (_, _, _, true) => 15,
                    _ => 0,
                };
                if code != 0 {
                    return LRESULT(code);
                }
            }
            if y < (37.0 * dpi) as i32 && x > (74.0 * dpi) as i32 {
                LRESULT(2)
            } else {
                LRESULT(1)
            }
        }
        WM_GETMINMAXINFO => {
            let result = DefWindowProcW(hwnd, msg, wparam, lparam);
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            let dpi = get_dpi_scale(hwnd).max(0.5);
            info.ptMinTrackSize.x = (650.0 * dpi) as i32;
            info.ptMinTrackSize.y = (420.0 * dpi) as i32;
            result
        }
        WM_DPICHANGED => {
            let r = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = PostMessageW(hwnd, WAKE, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_SIZE => {
            let _ = PostMessageW(hwnd, WAKE, WPARAM(0), LPARAM(0));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            let result = DefWindowProcW(hwnd, msg, wparam, lparam);
            let _ = PostMessageW(hwnd, WAKE, WPARAM(0), LPARAM(0));
            result
        }
        WM_ERASEBKGND | WM_NCACTIVATE => LRESULT(1),
        WAKE | MOUSE_LEAVE | WM_MOUSEMOVE | WM_CLOSE | WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR
        | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_MOUSEWHEEL => {
            crate::dispatch_finder_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
