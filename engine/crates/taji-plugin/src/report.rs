//! What an arm says as it links ([`Report`]) and how it fails ([`Failed`]), shared by [`crate::channel::Channel`]
//! and [`crate::remote::Remote`].

/// One thing an arm says as it links or serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// The step it waits on.
    At(String),
    /// A QR code the user scans.
    Scan(String),
    /// A code the user types instead of scanning.
    Code(String),
    /// A URL the user opens to act: a sign-in or a consent page.
    Open(String),
    /// A remote arm's serving stopped and is starting again, `why` a sentence.
    Reconnecting(String),
    /// A remote arm serving again after [`Said::Reconnecting`].
    Serving,
}

/// What an arm's `link` says as it goes.
pub struct Report {
    say: Box<dyn Fn(Said) + Send + Sync>,
}

impl Report {
    /// A report that hands each [`Said`] to `say`.
    pub fn new(say: impl Fn(Said) + Send + Sync + 'static) -> Self {
        Self { say: Box::new(say) }
    }

    /// Says the step the arm waits on.
    pub fn at(&self, step: &str) {
        (self.say)(Said::At(step.to_string()));
    }

    /// Says a QR code the user must scan, newest replacing the last.
    pub fn scan(&self, qr: String) {
        (self.say)(Said::Scan(qr));
    }

    /// The code the user types on their phone instead of scanning, newest replacing the last.
    pub fn code(&self, code: String) {
        (self.say)(Said::Code(code));
    }

    /// A URL the user opens to act: a sign-in or a consent page.
    pub fn open(&self, url: String) {
        (self.say)(Said::Open(url));
    }

    /// Serving stopped and is starting again; `why` a sentence.
    pub fn reconnecting(&self, why: String) {
        (self.say)(Said::Reconnecting(why));
    }

    /// Serving again after [`Report::reconnecting`].
    pub fn serving(&self) {
        (self.say)(Said::Serving);
    }
}

/// The platform or the OS said no / nothing reached it.
/// `Word` names a refusal word (e.g. `"no_chat"`), whose sentence the form's `refusals` holds.
#[derive(Debug, Clone)]
pub enum Failed {
    /// The platform or the OS refused; the sentence says why.
    Refused(String),
    /// Nothing reached the platform; the sentence says why.
    Unreached(String),
    /// A refusal word, whose sentence the form's `refusals` holds.
    Word(String),
}
