//! Stadium error taxonomy. thiserror only (no anyhow).

/// Journal-layer errors. `Unavailable` is the money-lane halt trigger
/// (journal down => refuse intents + halt trading, reconcile
/// read-only).
#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("journal unavailable: {0}")]
    Unavailable(String),
    #[error("payload codec: {0}")]
    PayloadCodec(String),
    #[error("backend: {0}")]
    Backend(String),
    /// Another seat owns `claim_key` in some account of this venue (`Some`), or an unowned
    /// position sits on it (`None`). Nothing was appended.
    #[error("ownership conflict on {claim_key}: owner {owner:?}")]
    OwnershipConflict {
        claim_key: String,
        owner: Option<String>,
    },
    /// The `claims` row names `row_owner` while the caller's own account fold names `fold_owner`:
    /// a claim was recorded outside the claiming transaction. Nothing was appended; the caller
    /// halts globally.
    #[error("ownership contradiction on {claim_key}: row {row_owner}, fold {fold_owner}")]
    OwnershipContradiction {
        claim_key: String,
        row_owner: String,
        fold_owner: String,
    },
    /// An `IntentReceived` whose `intent_id` another stream already holds: an intent is one
    /// order on one account, so a second account's copy is refused, never deduped. Nothing was
    /// appended.
    #[error("intent {intent_id} is already {stream_id}'s")]
    IntentIdOnAnotherStream {
        intent_id: uuid::Uuid,
        stream_id: String,
    },
    /// The journal was drained because its owner is being replaced, and the next one replays
    /// what it holds. Nothing was appended. No durability failure, so it halts nothing.
    #[error("the journal was drained: its root is being replaced")]
    Drained,
}

/// Top-level stadium error.
#[derive(Debug, thiserror::Error)]
pub enum StadiumError {
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("brokerage: {0}")]
    Brokerage(String),
    /// A submit whose account's order task had ended before it took it, under an id no journal
    /// row holds: NO ORDER EXISTS.
    #[error("trading is halted: this account's order task has ended; nothing was sent")]
    NeverSent,
    /// A venue read refused for its rate: nothing was read or booked.
    #[error("rate limited, retry after {retry_after_ms} ms")]
    RateLimited { retry_after_ms: u64 },
    /// A boot-time CONFIG failure (partial-warmup refusal) — distinct from `Brokerage`, which is
    /// reserved for genuine broker IO/protocol failures.
    #[error("config: {0}")]
    Config(String),
    /// **AMBIGUOUS SUBMIT**: this intent was NOT placed, and whether an order for it exists at
    /// the venue is UNKNOWN. The caller must neither retry it nor report an outcome for it.
    ///
    /// # Why this is its own variant and not `Brokerage`
    ///
    /// A host's submit path has to ACT on this reply. Inside `Brokerage(String)` it could not
    /// tell it from "the account actor never answered", so it would halt
    /// `HaltTaxonomy::ActorTaskDied` about an actor that is alive and abandon every LATER intent
    /// of the same job, though those legs were never committed and would place normally. A
    /// distinguishable reply is the only thing that lets that seam be honest, and a `String`
    /// inside one variant is not distinguishable.
    ///
    /// # What a caller may and may not do with it
    ///
    /// | | |
    /// |---|---|
    /// | MUST NOT | re-POST this intent, under this id or a fresh one: reconcile Phase A adopts or LOSTs it. A fresh id evades the journal's dedupe without evading the BROKER, so it is a double-place wearing a new key. |
    /// | MUST NOT | report `Accepted` or `Rejected` for it. Both are claims about whether a position exists, and neither is established. |
    /// | SHOULD | page an operator, naming `intent_id`, and continue whatever OTHER work it had. |
    /// | MAY | continue: this says nothing about the account, the actor, or any other intent. It does NOT latch a halt (`AccountActor::escalate_durability_failure`'s non-halt arm). |
    ///
    /// Resolution belongs to reconcile Phase A, which adopts the order if the venue echoes it and
    /// terminalizes it `ReconcilerLostIntent`/`Unknown` if not.
    #[error("ambiguous submit for intent {intent_id}: {detail}")]
    AmbiguousSubmit {
        /// The intent whose fate is unknown — the identity an operator reconciles on.
        intent_id: uuid::Uuid,
        /// Which of the ambiguous shapes this is, in words an operator can act on.
        detail: String,
    },
}

impl StadiumError {
    /// A venue read's error, keeping a rate-limit refusal distinguishable.
    #[must_use]
    pub fn from_venue(e: taji_brokerage::error::BrokerageError) -> Self {
        match e {
            taji_brokerage::error::BrokerageError::RateLimited { retry_after_ms } => {
                Self::RateLimited { retry_after_ms }
            }
            e => Self::Brokerage(e.to_string()),
        }
    }
}
