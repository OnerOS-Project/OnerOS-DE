//! What polkit asks for, on its way from the bus to the window.

/// Between the fields. No text on D-Bus has it.
const GAP: char = '\0';

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// Such as `org.freedesktop.udisks2.filesystem-mount`.
    pub action: String,
    /// For people, in the language we registered with.
    pub message: String,
    /// The process that wants something, if polkit tells.
    pub asker: Option<u32>,
    /// Names this request. Not for the eyes of others.
    pub cookie: String,
    /// Whose password would do.
    pub users: Vec<u32>,
}

impl Request {
    pub fn encode(&self) -> String {
        let users: Vec<String> = self.users.iter().map(u32::to_string).collect();
        let asker = self.asker.map(|asker| asker.to_string());
        [
            self.action.as_str(),
            &self.message,
            &asker.unwrap_or_default(),
            &self.cookie,
            &users.join(","),
        ]
        .join(&GAP.to_string())
    }

    pub fn decode(text: &str) -> Option<Self> {
        let fields: Vec<&str> = text.split(GAP).collect();
        let [action, message, asker, cookie, users] = fields[..] else {
            return None;
        };
        let users: Result<Vec<u32>, _> = users.split(',').map(str::parse).collect();
        Some(Self {
            action: action.to_owned(),
            message: message.to_owned(),
            asker: asker.parse().ok(),
            cookie: cookie.to_owned(),
            users: users.ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_way() {
        let request = Request {
            action: "org.example.act".to_owned(),
            message: "Hasło,\nproszę".to_owned(),
            asker: None,
            cookie: "7-abc".to_owned(),
            users: vec![1000, 0],
        };
        assert_eq!(Request::decode(&request.encode()), Some(request));
        for broken in ["", "a\0b", "a\0b\0\0c\0", "a\0b\0\0c\0x"] {
            assert_eq!(Request::decode(broken), None);
        }
    }
}
