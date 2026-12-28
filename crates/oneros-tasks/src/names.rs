//! Which processes are applications, and what they are called.

use std::collections::HashMap;

use oneros_core::entry::Entry;
use oneros_core::programs;
use oneros_draw::Icon;
use oneros_ui::kind;
use oneros_x11::clients::{Client, Clients};

/// A process with windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub name: String,
    pub icon: Icon,
    pub windows: Vec<u32>,
}

pub struct Names {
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
            .inspect_err(|error| eprintln!("oneros-tasks: cannot ask for windows: {error}"))
            .ok();
        Self { entries, clients }
    }

    #[cfg(test)]
    pub fn none() -> Self {
        Self {
            entries: Vec::new(),
            clients: None,
        }
    }

    /// Applications by the number of their process.
    pub fn applications(&mut self) -> HashMap<u32, Application> {
        let Some(clients) = &self.clients else {
            return HashMap::new();
        };
        match clients.list() {
            Ok(list) => sort(list, &self.entries),
            Err(error) => {
                eprintln!("oneros-tasks: cannot ask for windows: {error}");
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
    }
}
