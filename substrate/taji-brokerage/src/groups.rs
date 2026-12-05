//! An account's grouping of its positions, as a venue or the kernel holds
//! it: which quantity of which instrument each group holds.

use rust_decimal::Decimal;

/// The part of one position a group holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Member {
    /// `InstrumentPosition::instrument_id`'s spelling.
    pub instrument_id: String,
    /// Signed, long positive.
    pub qty: Decimal,
}

/// One group, the venue's or the kernel's; its holder may give it a new `id`
/// at any edit.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Membership {
    pub id: String,
    pub members: Vec<Member>,
}

/// One change to an account's groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupEdit {
    Create { members: Vec<Member> },
    Update { id: String, members: Vec<Member> },
    Split { id: String, parts: Vec<Vec<Member>> },
    Merge { ids: Vec<String> },
}

/// A request to change one account's groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regroup {
    pub account: String,
    pub edit: GroupEdit,
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    fn m(id: &str, qty: i64) -> Member {
        Member {
            instrument_id: id.into(),
            qty: Decimal::from(qty),
        }
    }

    #[test]
    fn the_four_edits_construct_and_compare() {
        let edits = [
            GroupEdit::Create {
                members: vec![m("A", 1)],
            },
            GroupEdit::Update {
                id: "g".into(),
                members: vec![m("A", 1)],
            },
            GroupEdit::Split {
                id: "g".into(),
                parts: vec![vec![m("A", 1)], vec![m("B", -1)]],
            },
            GroupEdit::Merge {
                ids: vec!["g".into(), "h".into()],
            },
        ];
        for (i, e) in edits.iter().enumerate() {
            let r = Regroup {
                account: "A1".into(),
                edit: e.clone(),
            };
            assert_eq!(r, r.clone());
            assert_eq!(
                edits.iter().filter(|o| **o == r.edit).count(),
                1,
                "edit {i}"
            );
        }
    }
}

#[cfg(all(test, feature = "kernel"))]
mod tests {
    use crate::error::BrokerageError;
    use crate::traits::{Money, VenueClock, VenueReads};
    use std::future::Future;
    use std::pin::Pin;

    struct Silent;

    impl VenueReads for Silent {
        fn money(
            &self,
            _account: &str,
        ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>> {
            Box::pin(async { Err(BrokerageError::Provider("no money".into())) })
        }

        fn clock(
            &self,
        ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Ok(None) })
        }
    }

    #[tokio::test]
    async fn groups_default_answers_none() {
        assert_eq!(Silent.groups("A1").await.unwrap(), None);
    }
}
