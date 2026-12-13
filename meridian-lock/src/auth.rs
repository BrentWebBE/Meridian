//! Checking the password with PAM, the system's authentication framework.
//!
//! PAM works as a conversation: it asks questions ("Password:") through
//! callbacks and we answer. Our answers come from what the user typed.
//! Modules may also send messages meant for the user ("The account is locked
//! due to 3 failed logins"); those are collected and shown on the lock
//! screen, never logged (audit #24).

use std::ffi::{CStr, CString};

use pam_client::{Context, ConversationHandler, ErrorCode, Flag};
use zeroize::Zeroizing;

/// The PAM service name; its rules are in `/etc/pam.d/meridian-lock`.
pub const SERVICE: &str = "meridian-lock";
pub const SERVICE_FILE: &str = "/etc/pam.d/meridian-lock";

/// How a password check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// The password was wrong (or PAM gave no reason).
    Rejected,
    /// Too many failed attempts (pam_faillock): even the right password is
    /// refused for a while.
    LockedOut,
    /// The password is right but has expired and must be changed first.
    PasswordExpired,
    /// The account itself has expired or is disabled.
    AccountExpired,
}

impl Outcome {
    /// What the lock screen says. `messages` are PAM's own words for the
    /// user, shown below ours when there are any.
    pub fn text(&self, messages: &[String]) -> String {
        let ours = match self {
            Outcome::Accepted => "",
            Outcome::Rejected => "That password is not right. Try again.",
            Outcome::LockedOut => {
                "Too many wrong passwords: this account is locked for a while. Wait, then try again."
            }
            Outcome::PasswordExpired => {
                "Your password has expired. Press Ctrl+Alt+F3, log in on the console and run passwd to set a new one."
            }
            Outcome::AccountExpired => {
                "This account has expired or is disabled. Ask the computer's administrator."
            }
        };
        let theirs: Vec<&str> = messages
            .iter()
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
            .collect();
        if theirs.is_empty() || *self == Outcome::Accepted {
            ours.to_string()
        } else {
            format!("{ours}\n{}", theirs.join("\n"))
        }
    }
}

/// Decide the outcome from PAM's two steps and its messages.
///
/// `authenticate` checks the password; `acct_mgmt` (run only when that
/// succeeded) checks that the account may log in.
pub fn classify(
    authenticate: Result<(), ErrorCode>,
    acct_mgmt: Option<Result<(), ErrorCode>>,
    messages: &[String],
) -> Outcome {
    match authenticate {
        Err(ErrorCode::MAXTRIES) => return Outcome::LockedOut,
        Err(_) => {
            // pam_faillock refuses with a plain AUTH_ERR and says why in a
            // message: "The account is locked due to 3 failed logins."
            let locked = messages.iter().any(|m| {
                let m = m.to_lowercase();
                m.contains("account is locked")
                    || m.contains("account locked")
                    || m.contains("left to unlock")
            });
            return if locked {
                Outcome::LockedOut
            } else {
                Outcome::Rejected
            };
        }
        Ok(()) => {}
    }
    match acct_mgmt {
        Some(Ok(())) => Outcome::Accepted,
        Some(Err(ErrorCode::NEW_AUTHTOK_REQD)) => Outcome::PasswordExpired,
        Some(Err(ErrorCode::ACCT_EXPIRED)) => Outcome::AccountExpired,
        Some(Err(_)) | None => Outcome::Rejected,
    }
}

/// Answers PAM's prompts. `Zeroizing` overwrites the password in memory
/// when this struct is dropped. Nothing here is ever printed or logged.
struct Answers {
    password: Zeroizing<String>,
    /// Messages from PAM modules for the user.
    messages: Vec<String>,
}

impl ConversationHandler for Answers {
    // A visible prompt would be the user name, which PAM already has.
    // (One-time-password setups ask visibly too; those are not supported.)
    fn prompt_echo_on(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        Err(ErrorCode::CONV_ERR)
    }

    // A hidden prompt is the password.
    fn prompt_echo_off(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        CString::new(self.password.as_bytes()).map_err(|_| ErrorCode::CONV_ERR)
    }

    fn text_info(&mut self, msg: &CStr) {
        self.messages.push(msg.to_string_lossy().into_owned());
    }

    fn error_msg(&mut self, msg: &CStr) {
        self.messages.push(msg.to_string_lossy().into_owned());
    }
}

/// Check `password` for `user`. Returns the outcome and PAM's messages.
///
/// This can take seconds (PAM delays after a wrong password), so call it
/// from a worker thread, never from the UI thread.
pub fn check(user: &str, password: Zeroizing<String>) -> (Outcome, Vec<String>) {
    let answers = Answers {
        password,
        messages: Vec::new(),
    };
    let Ok(mut context) = Context::new(SERVICE, Some(user), answers) else {
        return (Outcome::Rejected, Vec::new());
    };
    let authenticate = context.authenticate(Flag::NONE).map_err(|err| err.code());
    let acct_mgmt = authenticate
        .is_ok()
        .then(|| context.acct_mgmt(Flag::NONE).map_err(|err| err.code()));
    let messages = std::mem::take(&mut context.conversation_mut().messages);
    (classify(authenticate, acct_mgmt, &messages), messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_password_on_a_valid_account_is_accepted() {
        assert_eq!(classify(Ok(()), Some(Ok(())), &[]), Outcome::Accepted);
    }

    #[test]
    fn wrong_password_is_rejected() {
        assert_eq!(
            classify(Err(ErrorCode::AUTH_ERR), None, &[]),
            Outcome::Rejected
        );
    }

    #[test]
    fn faillock_is_recognised_by_its_message() {
        let messages = [
            "The account is locked due to 3 failed logins.".to_string(),
            "(9 minutes left to unlock)".to_string(),
        ];
        assert_eq!(
            classify(Err(ErrorCode::AUTH_ERR), None, &messages),
            Outcome::LockedOut
        );
        assert_eq!(
            classify(Err(ErrorCode::MAXTRIES), None, &[]),
            Outcome::LockedOut
        );
    }

    #[test]
    fn expired_password_and_account_are_told_apart() {
        assert_eq!(
            classify(Ok(()), Some(Err(ErrorCode::NEW_AUTHTOK_REQD)), &[]),
            Outcome::PasswordExpired
        );
        assert_eq!(
            classify(Ok(()), Some(Err(ErrorCode::ACCT_EXPIRED)), &[]),
            Outcome::AccountExpired
        );
        assert_eq!(
            classify(Ok(()), Some(Err(ErrorCode::PERM_DENIED)), &[]),
            Outcome::Rejected
        );
    }

    #[test]
    fn pam_messages_are_shown_below_ours() {
        let text = Outcome::LockedOut.text(&["(9 minutes left to unlock)".into(), "  ".into()]);
        assert!(text.starts_with("Too many wrong passwords"));
        assert!(text.ends_with("\n(9 minutes left to unlock)"));
        assert_eq!(
            Outcome::Rejected.text(&[]),
            "That password is not right. Try again."
        );
    }
}
