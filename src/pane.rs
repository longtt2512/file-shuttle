use crate::i18n as msg;
use crate::{fs::{self, Entry}, transfer::Side};
use std::{collections::HashSet, path::{Path, PathBuf}};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column { #[default] Name, Size, Date }

pub enum Navigation {
    Open(PathBuf),
    Back,
    Forward,
    Up,
    Reload,
}

pub struct Pane {
    pub side: Side,
    pub root: PathBuf,
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    search_keys: Vec<String>,
    pub visible: Vec<usize>,
    pub selected: HashSet<usize>,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub loading: bool,
    pub error: Option<String>,
    pub query: String,
    pub column: Column,
    pub descending: bool,
    pub scroll_to: Option<usize>,
    pub request_search: bool,
    pub generation: u64,
    pub listing: CancellationToken,
    anchor: Option<usize>,
    lead: Option<usize>,
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.listing.cancel();
    }
}

impl Pane {
    pub fn new(side: Side, root: PathBuf, path: PathBuf) -> Self {
        Self {
            side, root, path, entries: Vec::new(), visible: Vec::new(), selected: HashSet::new(),
            search_keys: Vec::new(), listing: CancellationToken::new(),
            back: Vec::new(), forward: Vec::new(), loading: false, error: None, generation: 0,
            query: String::new(), column: Column::Name, descending: false,
            anchor: None, lead: None, scroll_to: None, request_search: false,
        }
    }

    pub fn ready(&self) -> bool { !self.loading && self.error.is_none() && !self.path.as_os_str().is_empty() }

    pub fn navigate(&mut self, navigation: Navigation) -> bool {
        let reloading = matches!(navigation, Navigation::Reload);
        let target = match navigation {
            Navigation::Reload => self.path.clone(),
            Navigation::Back => {
                let Some(path) = self.back.pop() else { return false };
                self.forward.push(self.path.clone());
                path
            }
            Navigation::Forward => {
                let Some(path) = self.forward.pop() else { return false };
                self.back.push(self.path.clone());
                path
            }
            action => {
                let target = match action {
                    Navigation::Open(path) => path,
                    Navigation::Up => self.path.parent().unwrap_or(&self.path).to_owned(),
                    _ => unreachable!(),
                };
                if target == self.path || !fs::within(&self.root, &target) { return false; }
                self.back.push(self.path.clone());
                self.forward.clear();
                target
            }
        };
        if !fs::within(&self.root, &target) { return false; }
        if target != self.path {
            self.path = target;
            self.query.clear();
            self.scroll_to = Some(0);
        }
        if !reloading {
            self.clear_selection();
            self.entries.clear();
            self.search_keys.clear();
            self.visible.clear();
        }
        self.listing.cancel();
        self.listing = CancellationToken::new();
        self.loading = true;
        self.error = None;
        self.generation += 1;
        true
    }

    pub fn finish(&mut self, generation: u64, result: Result<Vec<Entry>, String>, hidden: bool) -> bool {
        if generation != self.generation { return false; }
        self.loading = false;
        match result {
            Ok(items) => {
                let selected: HashSet<_> = self.selection().map(|e| e.name.clone()).collect();
                let scroll = self.scroll_to;
                self.search_keys = items.iter().map(|item| fs::search_key(&item.name)).collect();
                self.entries = items;
                self.error = None;
                self.filter(hidden);
                self.scroll_to = scroll;
                if !selected.is_empty() {
                    self.selected.extend(self.visible.iter().copied().filter(|&i| selected.contains(&self.entries[i].name)));
                    self.anchor = self.visible.iter().copied().find(|i| self.selected.contains(i));
                    self.lead = self.anchor;
                }
            }
            Err(message) => {
                self.error = Some(message);
                self.clear_selection();
                self.visible.clear();
                self.entries.clear();
                self.search_keys.clear();
            }
        }
        true
    }

    pub fn filter(&mut self, hidden: bool) {
        let query = fs::search_key(self.query.trim());
        self.visible = self.entries.iter().enumerate()
            .filter(|(index, item)| (hidden || !item.name.starts_with('.')) &&
                (query.is_empty() || self.search_keys[*index].contains(&query)))
            .map(|(index, _)| index).collect();
        self.clear_selection();
        self.sort_visible();
        self.scroll_to = Some(0);
    }

    pub fn sort(&mut self, column: Column) {
        self.descending = if column == self.column { !self.descending } else { column != Column::Name };
        self.column = column;
        self.sort_visible();
        if self.selected.len() == 1 { self.reveal_selection(); }
    }

    fn sort_visible(&mut self) {
        let names = &self.search_keys;
        self.visible.sort_by(|&i, &j| {
            let (a, b) = (&self.entries[i], &self.entries[j]);
            let cmp = match self.column {
                Column::Name => names[i].cmp(&names[j]),
                Column::Size => a.size.cmp(&b.size),
                Column::Date => a.modified.cmp(&b.modified),
            };
            b.is_dir.cmp(&a.is_dir).then(if self.descending { cmp.reverse() } else { cmp })
                .then_with(|| names[i].cmp(&names[j])).then_with(|| a.name.cmp(&b.name))
        });
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.lead = None;
    }

    pub fn select(&mut self, index: usize, command: bool, shift: bool) {
        if !command { self.selected.clear(); }
        let range = self.anchor.and_then(|anchor| {
            let i = self.visible.iter().position(|&x| x == anchor)?;
            let j = self.visible.iter().position(|&x| x == index)?;
            Some(i.min(j)..=i.max(j))
        });
        if let Some(range) = range.filter(|_| shift) {
            self.selected.extend(self.visible[range].iter().copied());
        } else {
            if !self.selected.insert(index) { self.selected.remove(&index); }
            self.anchor = Some(index);
        }
        self.lead = Some(index);
    }

    pub fn move_selection(&mut self, down: bool, extend: bool) {
        if self.visible.is_empty() { return; }
        let index = self.lead.and_then(|lead| self.visible.iter().position(|&i| i == lead));
        let last = self.visible.len() - 1;
        let row = match (index, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
        };
        self.select(self.visible[row], false, extend);
        self.scroll_to = Some(row);
    }

    pub fn selection(&self) -> impl Iterator<Item = &Entry> {
        self.visible.iter().filter(|id| self.selected.contains(id)).map(|&i| &self.entries[i])
    }

    pub fn single_file(&self) -> Option<&Entry> {
        if self.selected.len() != 1 { return None; }
        let entry = self.entries.get(*self.selected.iter().next()?)?;
        (!entry.is_dir && !entry.is_link).then_some(entry)
    }

    pub fn reveal_selection(&mut self) {
        if let Some(index) = self.selected.iter().next() {
            self.scroll_to = self.visible.iter().position(|i| i == index);
        }
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().map(|entry| self.path.join(&entry.name)).collect()
    }

    /// Follow the visible order, limiting navigation to the selection when
    /// multiple files were selected. A reload can change every row index.
    pub fn preview_neighbors(&self, name: &str) -> (Option<usize>, Option<usize>) {
        let Some(row) = self.visible.iter().position(|&i| self.entries[i].name == name) else {
            return (None, None);
        };
        let available = |&r: &usize| {
            let i = self.visible[r];
            let entry = &self.entries[i];
            !entry.is_dir && !entry.is_link && (self.selected.len() <= 1 || self.selected.contains(&i))
        };
        let previous = (0..row).rev().find(available);
        let next = (row + 1..self.visible.len()).find(available);
        (previous, next)
    }

    pub fn selection_label(&self) -> String {
        if self.selected.is_empty() {
            if !self.query.is_empty() { return msg::results(self.visible.len()); }
            return msg::items(self.visible.len());
        }
        let size = self.selected.iter().map(|&index| &self.entries[index])
            .filter(|e| !e.is_dir).fold(0u64, |sum, e| sum.saturating_add(e.size));
        let mut label = msg::selected(self.selected.len());
        if size != 0 { label.push_str(&format!(" · {}", fs::size_text(size))); }
        label
    }

    pub fn quick_links(&self) -> impl Iterator<Item = (&'static str, PathBuf, &'static str)> + '_ {
        let (base, links) = match self.side {
            Side::Mac => (fs::home(), fs::MAC_LINKS),
            Side::Android => (self.root.clone(), fs::ANDROID_LINKS),
        };
        links.iter().map(move |&(label, subpath, icon)| {
            (label(), if subpath.is_empty() { base.clone() } else { base.join(Path::new(subpath)) }, icon)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pane() -> Pane { Pane::new(Side::Android, "/storage/card".into(), "/storage/card".into()) }

    #[test]
    fn stale_directory_response_cannot_win() {
        let mut p = pane();
        assert!(!p.navigate(Navigation::Up));
        assert!(p.navigate(Navigation::Reload));
        let old = p.listing.clone();
        assert!(p.navigate(Navigation::Open("/storage/card/DCIM".into())));
        assert!(old.is_cancelled());
        assert!(!p.listing.is_cancelled());
        assert!(!p.finish(1, Ok(vec![]), false));
        assert!(p.loading);
        assert!(p.finish(2, Err("Đã ngắt".into()), false));
        assert!(!p.loading);
        assert!(p.navigate(Navigation::Back));
        assert_eq!(p.path, p.root);
    }

    #[test]
    fn preview_never_leaves_the_visible_selection() {
        let mut p = pane();
        let entries = ["d.jpg", "B.txt", "a.jpg", ".hidden", "c.txt", "Directory", "copy.link"]
            .map(|name| Entry {
                name: name.into(), is_dir: name == "Directory", is_link: name == "copy.link",
                size: 1, modified: 0,
            });
        p.finish(0, Ok(entries.into()), false);
        assert_eq!(p.preview_neighbors("a.jpg"), (None, Some(2)));
        assert_eq!(p.preview_neighbors("c.txt"), (Some(2), Some(5)));
        p.select(2, false, false);
        p.select(0, true, false);
        assert_eq!(p.preview_neighbors("a.jpg"), (None, Some(5)));
        p.sort(Column::Name);
        assert_eq!(p.preview_neighbors("a.jpg"), (Some(1), None));
        p.query = "jpg".into();
        p.filter(false);
        assert_eq!(p.preview_neighbors("d.jpg"), (None, Some(1)));
        assert_eq!(p.preview_neighbors("B.txt"), (None, None));
        let token = p.listing.clone();
        drop(p);
        assert!(token.is_cancelled());
    }

    #[test]
    fn selection_follows_names_across_sort_and_filter() {
        let mut p = pane();
        p.finish(0, Ok(["C", "A", "B", ".D"].map(|s| Entry::folder(s.into())).into()), false);
        assert_eq!(p.visible, [1,2,0]);
        p.select(1, false, false);
        p.select(2, false, true);
        p.sort(Column::Name);
        assert_eq!(p.selection().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["B", "A"]);
        p.query = "c".into();
        p.filter(true);
        assert_eq!(p.visible, [0]);
        assert!(p.selected.is_empty());
    }
}
