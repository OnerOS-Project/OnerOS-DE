//! Which processes are applications, and what they are called.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use oneros_core::appearance::Appearance;
use oneros_core::entry::Entry;
use oneros_core::programs;
use oneros_draw::{Icon, Pixmap};
use oneros_icons::Shelf;
use oneros_ui::kind;
use oneros_x11::clients::{Client, Clients};

/// A process with windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub name: String,
    pub icon: Icon,
    pub windows: Vec<u32>,
}

/// Programs that run others, so they say nothing about an application.
const COMMON: [&str; 10] = [
    "sh", "bash", "env", "python", "python3", "perl", "java", "node", "flatpak", "wine",
];
/// Pixels of an icon.
const SIDE: u32 = 20;

pub struct Names {
    shelf: Shelf,
    /// Icons in the theme by the name of a process.
    icons: RefCell<HashMap<String, Option<String>>>,
    entries: Vec<Entry>,
    clients: Option<Clients>,
}

impl Names {
    pub fn load() -> Self {
        let mut entries = programs::own();
        entries.extend(programs::entries(
            &programs::directories(),
            &programs::language(),
        ));
        let clients = Clients::new()
            .inspect_err(|error| {
                oneros_core::note!("oneros-tasks: cannot ask for windows: {error}")
            })
            .ok();
        Self {
            shelf: Shelf::new(&Appearance::default()),
            icons: RefCell::default(),
            entries,
            clients,
        }
    }

    #[cfg(test)]
    pub fn none() -> Self {
        Self {
            shelf: Shelf::new(&Appearance::default()),
            icons: RefCell::default(),
            entries: Vec::new(),
            clients: None,
        }
    }

    /// Use the icons that these settings want.
    pub fn style(&mut self, appearance: &Appearance) {
        if !self.shelf.is_for(appearance) {
            self.shelf = Shelf::new(appearance);
        }
    }

    /// Our own symbol for a process, or a picture from the theme. The picture
    /// comes first if the user wants that, or if there is no symbol.
    pub fn picture(&self, process: &str, own: Icon) -> Option<Rc<Pixmap>> {
        let unknown = matches!(own, Icon::Window | Icon::Process);
        if !unknown && !self.shelf.is_first(programs::is_ours(process)) {
            return None;
        }
        let mut icons = self.icons.borrow_mut();
        if !icons.contains_key(process) {
            icons.insert(process.to_owned(), icon(process, &self.entries));
        }
        let name = icons.get(process)?.as_ref()?;
        self.shelf.get(name, SIDE)
    }

    /// Applications by the number of their process.
    pub fn applications(&mut self) -> HashMap<u32, Application> {
        let Some(clients) = &self.clients else {
            return HashMap::new();
        };
        match clients.list() {
            Ok(list) => sort(list, &self.entries),
            Err(error) => {
                oneros_core::note!("oneros-tasks: cannot ask for windows: {error}");
                self.clients = None;
                HashMap::new()
            }
        }
    }

    /// Ask an application to close its windows. Returns whether it was asked.
    pub fn close(&self, windows: &[u32]) -> bool {
        self.clients.as_ref().is_some_and(|clients| {
            !windows.is_empty() && windows.iter().all(|window| clients.close(*window).is_ok())
        })
    }
}

/// Name of the icon for a program.
fn icon(process: &str, entries: &[Entry]) -> Option<String> {
    let entry = entries.iter().find(|entry| entry.is_named(process));
    let entry = entry.or_else(|| {
        let mut owners = entries.iter().filter(|entry| entry.owns(process));
        owners.next().filter(|_| !COMMON.contains(&process))
    });
    entry.and_then(|entry| entry.icon.clone())
}

fn sort(clients: Vec<Client>, entries: &[Entry]) -> HashMap<u32, Application> {
    let mut found: HashMap<u32, Application> = HashMap::new();
    for client in clients {
        let application = found.entry(client.pid).or_insert_with(|| {
            let class = client.class.as_str();
            let entry = entries.iter().find(|entry| entry.is_named(class));
            let entry = entry.or_else(|| entries.iter().find(|entry| entry.owns(class)));
            Application {
                name: entry.map_or_else(|| capital(class), |entry| entry.name.clone()),
                icon: entry.and_then(kind::icon).unwrap_or(Icon::Window),
                windows: Vec::new(),
            }
        });
        application.windows.push(client.window);
    }
    found
}

fn capital(class: &str) -> String {
    let mut letters = class.chars();
    let Some(first) = letters.next() else {
        return "Bez nazwy".to_owned();
    };
    first.to_uppercase().chain(letters).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_of_one_process_are_one_application() {
        let client = |window, pid, class: &str| Client {
            window,
            pid,
            class: class.to_owned(),
        };
        let text = "[Desktop Entry]\nType=Application\nName=Przeglądarka\nExec=web\nCategories=WebBrowser;\n";
        let entries = vec![Entry::parse("org.web", text, "pl").unwrap()];
        let list = vec![
            client(1, 10, "Web"),
            client(2, 10, "Web"),
            client(3, 11, "gimp"),
        ];
        let found = sort(list, &entries);
        assert_eq!(found.len(), 2);
        assert_eq!(found[&10].name, "Przeglądarka");
        assert_eq!((found[&10].icon, found[&10].windows.len()), (Icon::Web, 2));
        assert_eq!(found[&11].name, "Gimp");
        let text = "[Desktop Entry]\nType=Application\nName=X\nExec=python3 x\nIcon=x\n";
        let entries = vec![Entry::parse("org.x", text, "pl").unwrap()];
        assert_eq!(icon("x", &entries).as_deref(), Some("x"));
        assert_eq!(icon("python3", &entries), None);
    }
}
