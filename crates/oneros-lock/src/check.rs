//! Asks PAM whether one password is right. Runs in a process of its own,
//! because PAM may wait for seconds and its modules are not ours.

use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::process::ExitCode;
use std::time::Duration;

use nix::unistd::{Uid, User};
use nonstick::{
    AuthnFlags, ConversationAdapter, ErrorCode, Result, Transaction as _, TransactionBuilder,
};
use zeroize::Zeroizing;

use crate::PREVIEW;
use crate::wire::MAX_PASSWORD;

struct Answer(Zeroizing<String>);

impl ConversationAdapter for Answer {
    fn prompt(&self, _: impl AsRef<OsStr>) -> Result<OsString> {
        // The account is known. We cannot show other questions.
        Err(ErrorCode::ConversationError)
    }

    fn masked_prompt(&self, _: impl AsRef<OsStr>) -> Result<OsString> {
        Ok(OsString::from(self.0.as_str()))
    }

    fn error_msg(&self, _: impl AsRef<OsStr>) {}

    fn info_msg(&self, _: impl AsRef<OsStr>) {}
}

fn ask(user: &str, password: Zeroizing<String>) -> Result<()> {
    let mut transaction = TransactionBuilder::new_with_service(oneros_core::lock::SERVICE)
        .username(user)
        .build(Answer(password).into_conversation())?;
    transaction.authenticate(AuthnFlags::DISALLOW_NULL_AUTHTOK)?;
    transaction.account_management(AuthnFlags::DISALLOW_NULL_AUTHTOK)
}

fn password() -> Option<Zeroizing<String>> {
    // With room from the start: growing would leave copies behind.
    let mut text = Zeroizing::new(String::with_capacity(MAX_PASSWORD + 1));
    let mut input = std::io::stdin().take(MAX_PASSWORD as u64 + 1);
    input.read_to_string(&mut text).ok()?;
    (!text.is_empty() && text.len() <= MAX_PASSWORD).then_some(text)
}

/// Success means that the password is right. Everything else is a refusal.
pub fn run(preview: bool) -> ExitCode {
    let Some(password) = password() else {
        return ExitCode::FAILURE;
    };
    if preview {
        // As long as PAM usually takes, so that it can be seen.
        std::thread::sleep(Duration::from_millis(500));
        return if *password == PREVIEW {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let Ok(Some(user)) = User::from_uid(Uid::current()) else {
        oneros_core::note!("oneros-lock: this account has no name");
        return ExitCode::FAILURE;
    };
    match ask(&user.name, password) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-lock: refused: {error}");
            ExitCode::FAILURE
        }
    }
}
