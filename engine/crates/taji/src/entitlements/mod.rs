//! `taji::entitlements` — what this device has linked and how: venue linking
//! (the pasted-key ceremony and the OAuth sign-in), the vault that seals every
//! credential, a bars provider's key, and the standing per-class `prefer`
//! answer.

/// The link ceremony's host half: a candidate checked by its venue's `Auth`,
/// the secret's vault store/read/delete and the
/// non-secret presence marker. `pub mod`: `kernel.rs` runs [`ceremony::link`]
/// and seals what it returns.
pub mod ceremony;
/// A bars provider's API key in the vault (`link/data`). `pub mod`: `kernel.rs`
/// seals and drops it, and a metered fetch reads it per request.
pub mod data_key;
/// The device that opens the vault's second slot (Touch ID): the one place
/// that names an OS. Only `vault.rs` reaches the secret it answers.
pub(crate) mod device;
/// Every link form as a guided flow, `GET /read/flows`: its steps, whether it
/// is done and where it stands, derived on each read.
pub mod flows;
/// The link forms the sheet draws, `GET /read/link/forms`: each form's words
/// its declaration's, what it posts the kernel's.
pub mod forms;
/// What is linked, over the wire (`GET /read/link`) — the venue the order path
/// came up on. `pub mod`: `kernel.rs` builds the wire root from it.
pub mod link;
/// The one link in flight and the last one's outcome (`link.linking`,
/// `link.last`). `pub mod`: `kernel.rs` holds one on `App`.
pub mod linking;
/// The venue sign-in ceremony (authorization code + PKCE on a loopback
/// listener) — the second way a venue is linked, beside `ceremony.rs`'s pasted
/// key pair. `pub mod`: `kernel.rs` starts it and seals what it returns.
pub mod oauth;
/// The standing per-class answer to "which account, which provider"
/// (`link.prefer`), which the router reads before it ranks anything.
pub mod prefer;
/// The device vault's session (BYO AI) — the minted password, the sealed
/// marker, and the four ops the Sources surface drives. `pub mod`: `kernel.rs`
/// reads the state on every payload build and drives seal/unlock/forget.
pub mod vault;

/// App-facing ceremony entry points: the orchestrators, their outcome and data
/// types.
pub use ceremony::{
    CeremonyOutcome, CredentialStorageError, Credentials, DisconnectOutcome, LinkSlots, Linked,
    LoginRecord, MarkerState, Seal, disconnect_ceremony, linked_venue, persist_link,
    read_venue_oauth, record_env, store_venue_credential, store_venue_login, store_venue_oauth,
    today,
};

/// A provider's plan tier. Only a key-linked data provider's varies at runtime,
/// detected by the ceremony's tier probe; the flat enum admits meaningless pairings such as
/// a feed-only provider paired with the paid tier, which nothing constructs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanTier {
    /// The tier probe ran but returned an
    /// inconclusive/undetected result (network failure, unexpected error
    /// shape, or the documented 406 connection-limit collision). Reads as
    /// [`PlanTier::Basic`], the floor. Never guess in either direction.
    Undetected,
    /// Basic (free tier): SIP delayed 15m, indicative options feed.
    /// Taji reads no single-exchange feed, so this tier has no real-time
    /// equity data at all.
    Basic,
    /// Algo Trader Plus (paid): real-time SIP + OPRA. The enum
    /// name simplifies "a SIP-bearing plan" deliberately; the
    /// rendered consequence text and provenance stamp stay literally true
    /// for any such plan.
    AlgoTraderPlus,
}
