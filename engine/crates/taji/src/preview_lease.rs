//! The window's indicator previews, held as leases so a preview never outlives
//! the window that made it. The first `update_indicator` with `preview` on a
//! binding opens a lease on the params it held before (its base), owned by the
//! window's `/ws/live` connection (`client`), and each preview keeps the params
//! it showed. Ok (`was`), any recorded update, a Cancel previewing the base
//! back, the binding's removal, or an undo or redo that moved it ends the lease.
//! The owner's connection closing reverts the binding to its base, no undo step,
//! unless another open connection previewed last, which then owns it (a
//! reconnect's preview racing the old connection's close); a lease no open
//! connection owns reverts after no post for [`LEASE`]. A revert says the
//! params the lease last showed (`expect`), so any change since refuses it
//! (the kernel's `revert_previews`).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::Value;
use taji_chart_objects::{AgentCommand, ObjectId};
use taji_types::DeskId;

use crate::agent_dispatch::same_params;

/// How long a lease no open connection owns stands with no post on it.
pub const LEASE: Duration = Duration::from_secs(10 * 60);

/// One binding's open preview.
#[derive(Debug, Clone, PartialEq)]
pub struct Lease {
    pub desk: DeskId,
    pub pane: u32,
    /// The params the binding held before the first preview.
    pub base: Value,
    /// The params the last preview showed: a revert expects them.
    pub shown: Value,
    /// The open connection that owns it, `None` once none does.
    pub client: Option<String>,
    /// The open connection whose preview came last.
    pub last: Option<String>,
    pub at: Instant,
}

#[derive(Debug, Default)]
pub struct Leases {
    open: HashMap<ObjectId, Lease>,
    /// Connections whose `/ws/live` closed: a preview naming one is owned by none.
    closed: HashSet<String>,
}

impl Leases {
    /// `command` applied on `desk`; `held` is the target binding's params
    /// before it, read only for a preview.
    pub fn landed(
        &mut self,
        desk: DeskId,
        command: &AgentCommand,
        held: Option<Value>,
        now: Instant,
    ) {
        match command {
            AgentCommand::UpdateIndicator(cmd) if cmd.preview => {
                let client = cmd
                    .client
                    .clone()
                    .filter(|client| !self.closed.contains(client));
                match self.open.get_mut(&cmd.id) {
                    // A Cancel previewing the base back ends it.
                    Some(lease) if same_params(&lease.base, &cmd.params) => {
                        self.open.remove(&cmd.id);
                    }
                    Some(lease) => {
                        lease.shown = cmd.params.clone();
                        lease.at = now;
                        lease.last.clone_from(&client);
                        // A lease no open connection owns is the previewing one's.
                        if lease.client.is_none() {
                            lease.client = client;
                        }
                    }
                    None => {
                        if let Some(base) = held.filter(|base| !same_params(base, &cmd.params)) {
                            self.open.insert(
                                cmd.id,
                                Lease {
                                    desk,
                                    pane: cmd.pane_id,
                                    base,
                                    shown: cmd.params.clone(),
                                    last: client.clone(),
                                    client,
                                    at: now,
                                },
                            );
                        }
                    }
                }
            }
            AgentCommand::UpdateIndicator(cmd) => {
                self.open.remove(&cmd.id);
            }
            AgentCommand::RemoveIndicator(cmd) => {
                self.open.remove(&cmd.id);
            }
            AgentCommand::DeleteObject(cmd) => {
                self.open.remove(&cmd.id);
            }
            _ => {}
        }
    }

    /// `client`'s connection closed: each lease it owns passes to the open
    /// connection that previewed last, else ends, returned to revert.
    pub fn gone(&mut self, client: &str) -> Vec<(ObjectId, Lease)> {
        self.closed.insert(client.to_string());
        let closed = &self.closed;
        for lease in self.open.values_mut() {
            if lease.client.as_deref() == Some(client)
                && let Some(last) = lease.last.as_ref().filter(|last| !closed.contains(*last))
            {
                lease.client = Some(last.clone());
            }
            if lease.last.as_deref() == Some(client) {
                lease.last = None;
            }
        }
        self.take(|lease| lease.client.as_deref() == Some(client))
    }

    /// The leases no open connection owns with no post for [`LEASE`] by
    /// `now`, ended: an open window's dialog is never swept.
    pub fn due(&mut self, now: Instant) -> Vec<(ObjectId, Lease)> {
        self.take(|lease| lease.client.is_none() && now.duration_since(lease.at) >= LEASE)
    }

    /// End every lease whose binding no longer shows what its last preview
    /// did (`held`, its params now): an undo or redo moved it, and a revert
    /// would undo that.
    pub fn settle(&mut self, held: impl Fn(&Lease, ObjectId) -> Option<Value>) {
        self.open.retain(|id, lease| {
            held(lease, *id).is_some_and(|now| same_params(&now, &lease.shown))
        });
    }

    /// End `id`'s lease, if one stands, reverting nothing.
    pub fn end(&mut self, id: ObjectId) {
        self.open.remove(&id);
    }

    fn take(&mut self, ended: impl Fn(&Lease) -> bool) -> Vec<(ObjectId, Lease)> {
        let ids: Vec<ObjectId> = self
            .open
            .iter()
            .filter(|(_, lease)| ended(lease))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.open.remove(&id).map(|lease| (id, lease)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use taji_chart_objects::{RemoveIndicatorCmd, UpdateIndicatorCmd};

    fn update(
        id: ObjectId,
        period: u32,
        preview: bool,
        was: Option<u32>,
        client: Option<&str>,
    ) -> AgentCommand {
        AgentCommand::UpdateIndicator(UpdateIndicatorCmd {
            pane_id: 1,
            id,
            params: json!({ "period": period }),
            preview,
            was: was.map(|period| json!({ "period": period })),
            expect: None,
            client: client.map(str::to_string),
        })
    }

    fn opened(id: ObjectId, client: Option<&str>) -> (Leases, DeskId, Instant) {
        let (mut leases, desk, now) = (
            Leases::default(),
            DeskId(taji_types::ids::mint("desk")),
            Instant::now(),
        );
        leases.landed(
            desk,
            &update(id, 50, true, None, client),
            Some(json!({ "period": 9 })),
            now,
        );
        (leases, desk, now)
    }

    #[test]
    fn a_closed_connection_ends_its_own_leases_alone_expecting_what_they_showed() {
        let (a, b) = (ObjectId::new(), ObjectId::new());
        let (mut leases, desk, now) = opened(a, Some("one"));
        leases.landed(desk, &update(a, 60, true, None, Some("one")), None, now);
        leases.landed(
            desk,
            &update(b, 20, true, None, Some("two")),
            Some(json!({ "period": 14 })),
            now,
        );
        let gone = leases.gone("one");
        assert_eq!(gone.len(), 1);
        assert_eq!(
            (gone[0].0, &gone[0].1.base, &gone[0].1.shown),
            (a, &json!({ "period": 9 }), &json!({ "period": 60 }))
        );
        assert!(leases.gone("one").is_empty(), "ended once");
        assert_eq!(leases.gone("two").len(), 1);
    }

    #[test]
    fn ok_a_cancel_and_the_bindings_removal_end_it() {
        let id = ObjectId::new();
        let (mut leases, desk, now) = opened(id, Some("one"));
        leases.landed(
            desk,
            &update(id, 50, false, Some(9), Some("one")),
            None,
            now,
        );
        assert!(leases.gone("one").is_empty(), "Ok ended it");

        let (mut leases, desk, now) = opened(id, Some("one"));
        // `9.0` is the base's 9: compared as params, not as JSON.
        let mut back = update(id, 9, true, None, Some("one"));
        if let AgentCommand::UpdateIndicator(cmd) = &mut back {
            cmd.params = json!({ "period": 9.0 });
        }
        leases.landed(desk, &back, Some(json!({ "period": 50 })), now);
        assert!(
            leases.gone("one").is_empty(),
            "the base previewed back ended it"
        );

        let (mut leases, desk, _) = opened(id, Some("one"));
        leases.landed(
            desk,
            &AgentCommand::RemoveIndicator(RemoveIndicatorCmd { pane_id: 1, id }),
            None,
            now,
        );
        assert!(leases.gone("one").is_empty(), "the binding gone ended it");
    }

    /// A reconnect's preview, under its new connection, lands before the old
    /// connection's close is heard: the close passes the lease on, reverting
    /// nothing. Another open connection's preview takes no lease: its close
    /// leaves the first owner owning it.
    #[test]
    fn a_lease_two_connections_previewed_reverts_when_the_last_of_them_closes() {
        for (case, owner, previews, closed, last) in [
            ("a reconnect", "old", &[(70, "new")][..], "old", "new"),
            (
                "another connection, then the owner again",
                "one",
                &[(70, "two"), (80, "one")],
                "two",
                "one",
            ),
        ] {
            let id = ObjectId::new();
            let (mut leases, desk, now) = opened(id, Some(owner));
            for &(period, client) in previews {
                leases.landed(
                    desk,
                    &update(id, period, true, None, Some(client)),
                    None,
                    now,
                );
            }
            assert!(leases.gone(closed).is_empty(), "{case}: not reverted");
            let gone = leases.gone(last);
            assert_eq!(
                (gone.len(), &gone[0].1.base),
                (1, &json!({ "period": 9 })),
                "{case}"
            );
        }
    }

    /// A preview named by a connection already closed is owned by none, so the
    /// sweep reverts it; one an open connection owns is never swept.
    #[test]
    fn only_a_lease_no_open_connection_owns_falls_due() {
        let id = ObjectId::new();
        let (mut leases, _, now) = opened(id, Some("one"));
        assert!(
            leases.due(now + LEASE * 2).is_empty(),
            "an open window's dialog is not swept"
        );

        let (mut leases, desk, now) = (
            Leases::default(),
            DeskId(taji_types::ids::mint("desk")),
            Instant::now(),
        );
        assert!(leases.gone("dead").is_empty());
        leases.landed(
            desk,
            &update(id, 50, true, None, Some("dead")),
            Some(json!({ "period": 9 })),
            now,
        );
        let later = now + LEASE / 2;
        leases.landed(desk, &update(id, 60, true, None, None), None, later);
        assert!(leases.due(now + LEASE).is_empty(), "renewed");
        assert_eq!(leases.due(later + LEASE).len(), 1);
    }

    /// An undo or redo that moved a previewed binding ends its lease, so no
    /// revert ever overwrites it.
    #[test]
    fn a_binding_moved_off_its_last_preview_settles_its_lease() {
        let (a, b) = (ObjectId::new(), ObjectId::new());
        let (mut leases, desk, now) = opened(a, Some("one"));
        leases.landed(
            desk,
            &update(b, 20, true, None, Some("one")),
            Some(json!({ "period": 14 })),
            now,
        );
        leases.settle(|_, id| {
            Some(if id == a {
                json!({ "period": 5 })
            } else {
                json!({ "period": 20 })
            })
        });
        let gone = leases.gone("one");
        assert_eq!(
            (gone.len(), gone[0].0),
            (1, b),
            "the undone one's lease ended"
        );
    }
}
