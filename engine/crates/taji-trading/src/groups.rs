//! An account's positions read as groups: each [`Membership`], the venue's
//! or the kernel's [`Store`], over the account node's own [`Position`] rows,
//! named by [`presets::recognize`] and priced from those rows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::execution::InstrumentPosition;
use taji_brokerage::intent::Instrument;
use taji_brokerage::presets::{self, HeldLeg};
use taji_brokerage::spread::Greeks;
use taji_brokerage::{GroupEdit, InstrumentClass, Member, Membership, Subject};

use crate::model::Position;
use crate::read_model::listed_id;

/// `trading/<acct>/groups`: the account's positions as groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Groups {
    /// `null` until the venue first answers its groups on the account.
    pub groups: Option<Vec<PositionGroup>>,
    /// Each held share or option quantity no group holds; `null` until the venue first answers its groups on the account.
    pub ungrouped: Option<Vec<GroupMember>>,
}

/// One group of an account's positions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PositionGroup {
    /// Names the group until its next change.
    pub id: String,
    /// The members' underlying as an item (`equity:SPY`).
    pub underlying: String,
    /// The strategy preset the members are `qty` copies of; `null` where none is.
    pub preset: Option<String>,
    /// The preset's name, else `Custom`.
    pub name: String,
    /// Combos of the preset; `null` without a preset.
    pub qty: Option<Decimal>,
    pub members: Vec<GroupMember>,
    /// Dollars: each member's basis × qty × multiplier, summed; `null` where any member's input is.
    pub cost: Option<Decimal>,
    /// Dollars: each member's mark × qty × multiplier, summed; `null` where any member's input is.
    pub value: Option<Decimal>,
    /// `value − cost`.
    pub unrealized: Option<Decimal>,
    /// Dollars: each member's row's `day_pnl` pro rata to the part it holds; `null` where any member's input is.
    pub day_pnl: Option<Decimal>,
    /// Each option member's per-share greeks × qty × multiplier, a share member's qty in delta; `null` where any option member's is.
    pub greeks: Option<Greeks>,
}

/// The part of one position a group holds, or no group holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupMember {
    /// As `Position.item`.
    pub item: String,
    /// Signed, long positive, whole.
    pub qty: Decimal,
}

/// `memberships` over `positions`; `None` is a venue not yet answered.
#[must_use]
pub fn groups_of(memberships: Option<&[Membership]>, positions: &[Position]) -> Groups {
    let Some(memberships) = memberships else {
        return Groups {
            groups: None,
            ungrouped: None,
        };
    };
    let groups: Vec<PositionGroup> = (memberships.iter())
        .filter_map(|m| group(m, positions))
        .collect();
    let ungrouped = (positions.iter())
        .filter(|p| {
            Instrument::of_symbol(&p.symbol).is_some_and(|i| {
                matches!(i.class(), InstrumentClass::Equity | InstrumentClass::Option)
            })
        })
        .filter_map(|p| {
            let grouped: Decimal = (groups.iter().flat_map(|g| &g.members))
                .filter(|m| m.item == p.item)
                .map(|m| m.qty)
                .sum();
            let rest = p.net - grouped;
            (!rest.is_zero() && rest.is_sign_negative() == p.net.is_sign_negative()).then(|| {
                GroupMember {
                    item: p.item.clone(),
                    qty: rest.normalize(),
                }
            })
        })
        .collect();
    Groups {
        groups: Some(groups),
        ungrouped: Some(ungrouped),
    }
}

/// Why an edit to an account's groups was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GroupRefusal {
    /// Malformed, a fractional or zero `qty`, or a part or group of one member.
    #[error("{0}")]
    BadAsk(String),
    /// No group of the account has this id.
    #[error("no group {0}")]
    NoGroup(String),
    /// A kernel rule, or the venue has not yet answered its groups.
    #[error("{0}")]
    Declined(String),
    /// The holder's refusal, in its words.
    #[error("{0}")]
    Refused(String),
    /// The kernel's file would not take the edit; the groups are as they were.
    #[error("the groups were not written: {0}")]
    Unsaved(String),
}

impl GroupRefusal {
    /// The wire's status and word.
    #[must_use]
    pub fn code(&self) -> (u16, &'static str) {
        match self {
            Self::BadAsk(_) => (400, "bad_ask"),
            Self::NoGroup(_) => (404, "no_group"),
            Self::Declined(_) => (409, "declined"),
            Self::Refused(_) => (409, "refused"),
            Self::Unsaved(_) => (500, "unsaved"),
        }
    }
}

/// The kernel's groups on an account whose venue holds none, in creation
/// order with members keyed by `Position.symbol`, and the file that keeps
/// them across a relaunch.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    path: PathBuf,
    pub(crate) groups: Vec<Membership>,
}

impl Store {
    /// `path`'s groups; an unreadable file reads as none, logged.
    pub(crate) fn load(path: PathBuf) -> Self {
        let read = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        };
        let groups = read.unwrap_or_else(|e| {
            log::warn!("the groups at {path:?} were not readable: {e}");
            Vec::new()
        });
        Self { path, groups }
    }

    /// Check `edit` against the kernel's rules, apply it and write the file,
    /// answering the ids of the groups it left.
    pub(crate) fn regroup(
        &mut self,
        edit: &GroupEdit,
        held: &BTreeMap<String, Decimal>,
    ) -> Result<Vec<String>, GroupRefusal> {
        let edit = keyed(edit);
        let (edited, left) = check(&self.groups, &edit, held)?;
        let before = self.groups.clone();
        let ids = apply(&mut self.groups, &edited, left);
        if let Err(e) = self.save() {
            self.groups = before;
            return Err(GroupRefusal::Unsaved(e.to_string()));
        }
        Ok(ids)
    }

    /// [`settle`], writing the file when a group moved. A failed write is
    /// logged: the next pass settles from the positions again. The venue's
    /// answered positions are the truth: an answered empty
    /// listing drops every group on the account.
    pub(crate) fn settle(&mut self, held: &BTreeMap<String, Decimal>) -> bool {
        let moved = settle(&mut self.groups, held);
        if moved && let Err(e) = self.save() {
            log::warn!("the groups were not written to {:?}: {e}", self.path);
        }
        moved
    }

    /// Written whole through a rename, as a plan is.
    fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(&self.groups)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &self.path)
    }
}

/// Where an edit the kernel's rules passed goes: the kernel's groups took it,
/// or it is the venue's to apply, spelled as the venue lists its positions.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Regrouping {
    Kept(Vec<String>),
    AtVenue(GroupEdit),
}

/// `edit` checked against the kernel's rules over the venue's `groups` and
/// its `listed` positions, spelled as `listed` spells each member.
pub(crate) fn at_venue(
    groups: &[Membership],
    edit: &GroupEdit,
    listed: &[InstrumentPosition],
) -> Result<GroupEdit, GroupRefusal> {
    let keyed_groups: Vec<Membership> = (groups.iter())
        .map(|g| Membership {
            id: g.id.clone(),
            members: respelled(&g.members, &listed_id),
        })
        .collect();
    let edit = keyed(edit);
    check(&keyed_groups, &edit, &held(listed))?;
    // `check` refused any member the listing does not hold.
    let spelling: BTreeMap<String, &str> = (listed.iter())
        .map(|p| (listed_id(&p.instrument_id), p.instrument_id.as_str()))
        .collect();
    Ok(spelled(&edit, &|symbol| spelling[symbol].to_string()))
}

/// `edit` with each member keyed by `Position.symbol`.
fn keyed(edit: &GroupEdit) -> GroupEdit {
    spelled(edit, &listed_id)
}

/// `members` with each `instrument_id` spelled by `spell`.
fn respelled(members: &[Member], spell: &dyn Fn(&str) -> String) -> Vec<Member> {
    (members.iter())
        .map(|m| Member {
            instrument_id: spell(&m.instrument_id),
            qty: m.qty.normalize(),
        })
        .collect()
}

/// `edit` with each member's `instrument_id` spelled by `spell`.
fn spelled(edit: &GroupEdit, spell: &dyn Fn(&str) -> String) -> GroupEdit {
    let key = |members: &[Member]| respelled(members, spell);
    match edit {
        GroupEdit::Create { members } => GroupEdit::Create {
            members: key(members),
        },
        GroupEdit::Update { id, members } => GroupEdit::Update {
            id: id.clone(),
            members: key(members),
        },
        GroupEdit::Split { id, parts } => GroupEdit::Split {
            id: id.clone(),
            parts: parts.iter().map(|p| key(p)).collect(),
        },
        GroupEdit::Merge { ids } => GroupEdit::Merge { ids: ids.clone() },
    }
}

/// Each held quantity of a venue's listing, by `Position.symbol`.
pub(crate) fn held(listed: &[InstrumentPosition]) -> BTreeMap<String, Decimal> {
    (listed.iter())
        .filter(|p| !p.side_quantity.is_zero())
        .map(|p| (listed_id(&p.instrument_id), p.side_quantity))
        .collect()
}

/// The kernel's rules, the same on every venue, checked before any write;
/// passed, the ids of the groups `edit` replaces and the member sets it
/// leaves in their place.
fn check<'a>(
    groups: &[Membership],
    edit: &'a GroupEdit,
    held: &BTreeMap<String, Decimal>,
) -> Result<(Vec<&'a str>, Vec<Vec<Member>>), GroupRefusal> {
    use GroupRefusal::{BadAsk, Declined};
    let named: Vec<&Member> = match edit {
        GroupEdit::Create { members } | GroupEdit::Update { members, .. } => {
            members.iter().collect()
        }
        GroupEdit::Split { parts, .. } => parts.iter().flatten().collect(),
        GroupEdit::Merge { .. } => Vec::new(),
    };
    if let Some(m) = named
        .iter()
        .find(|m| m.qty.is_zero() || !m.qty.fract().is_zero())
    {
        return Err(BadAsk(format!(
            "{} is not a whole quantity of {}",
            m.qty, m.instrument_id
        )));
    }
    let one = match edit {
        GroupEdit::Create { members } => members.len() < 2,
        GroupEdit::Update { members, .. } => members.len() == 1,
        GroupEdit::Split { parts, .. } => parts.is_empty() || parts.iter().any(|p| p.len() < 2),
        GroupEdit::Merge { ids } => {
            ids.len() < 2 || ids.iter().collect::<BTreeSet<_>>().len() < ids.len()
        }
    };
    if one {
        return Err(BadAsk("a group holds two or more members".into()));
    }
    let (edited, left) = leaves(groups, edit)?;
    for set in &left {
        if !(2..=4).contains(&set.len()) {
            return Err(Declined("a group holds 2 to 4 members".into()));
        }
        if set
            .iter()
            .map(|m| &m.instrument_id)
            .collect::<BTreeSet<_>>()
            .len()
            < set.len()
        {
            return Err(Declined("a group names each member once".into()));
        }
        let mut underlyings = BTreeSet::new();
        for m in set {
            let instrument = Instrument::of_symbol(&m.instrument_id)
                .filter(|i| matches!(i.class(), InstrumentClass::Equity | InstrumentClass::Option))
                .ok_or_else(|| {
                    Declined(format!("{} is not an equity or an option", m.instrument_id))
                })?;
            let item = Subject::Instrument(instrument);
            underlyings.insert(item.underlying().unwrap_or(item).to_string());
        }
        if underlyings.len() > 1 {
            return Err(Declined("a group's members share one underlying".into()));
        }
    }
    let mut asked: BTreeMap<&str, Decimal> = BTreeMap::new();
    for m in left.iter().flatten() {
        let net = held.get(&m.instrument_id).copied().unwrap_or_default();
        if net.is_zero() || net.is_sign_negative() != m.qty.is_sign_negative() {
            return Err(Declined(format!(
                "{} {} is not on the held side",
                m.qty, m.instrument_id
            )));
        }
        *asked.entry(&m.instrument_id).or_default() += m.qty.abs();
    }
    for (item, qty) in asked {
        let others: Decimal = (groups.iter())
            .filter(|g| !edited.contains(&g.id.as_str()))
            .flat_map(|g| &g.members)
            .filter(|m| m.instrument_id == item)
            .map(|m| m.qty.abs())
            .sum();
        let free = (held[item].abs() - others).max(Decimal::ZERO);
        if qty > free {
            return Err(Declined(format!(
                "{qty} of {item} is more than the {free} no other group holds"
            )));
        }
    }
    Ok((edited, left))
}

/// The ids of the groups `edit` replaces, and the member sets it leaves in
/// their place.
fn leaves<'a>(
    groups: &[Membership],
    edit: &'a GroupEdit,
) -> Result<(Vec<&'a str>, Vec<Vec<Member>>), GroupRefusal> {
    let find = |id: &str| {
        (groups.iter())
            .find(|g| g.id == id)
            .ok_or_else(|| GroupRefusal::NoGroup(id.to_string()))
    };
    Ok(match edit {
        GroupEdit::Create { members } => (Vec::new(), vec![members.clone()]),
        GroupEdit::Update { id, members } => {
            find(id)?;
            let left = if members.is_empty() {
                Vec::new()
            } else {
                vec![members.clone()]
            };
            (vec![id.as_str()], left)
        }
        GroupEdit::Split { id, parts } => {
            let group = find(id)?;
            let rest: Vec<Member> = (group.members.iter())
                .filter_map(|m| {
                    let taken: Decimal = (parts.iter().flatten())
                        .filter(|p| p.instrument_id == m.instrument_id)
                        .map(|p| p.qty)
                        .sum();
                    let qty = m.qty - taken;
                    (!qty.is_zero() && qty.is_sign_negative() == m.qty.is_sign_negative()).then(
                        || Member {
                            instrument_id: m.instrument_id.clone(),
                            qty,
                        },
                    )
                })
                .collect();
            let mut left = parts.clone();
            if rest.len() >= 2 {
                left.push(rest);
            }
            (vec![id.as_str()], left)
        }
        GroupEdit::Merge { ids } => {
            let mut union: Vec<Member> = Vec::new();
            for id in ids {
                for m in &find(id)?.members {
                    match union
                        .iter_mut()
                        .find(|u| u.instrument_id == m.instrument_id)
                    {
                        Some(u) => u.qty += m.qty,
                        None => union.push(m.clone()),
                    }
                }
            }
            (ids.iter().map(String::as_str).collect(), vec![union])
        }
    })
}

/// Put the sets a checked edit `left` in the place of the oldest group it
/// `edited`, each under a new id; their ids, in order.
fn apply(groups: &mut Vec<Membership>, edited: &[&str], left: Vec<Vec<Member>>) -> Vec<String> {
    let at = (groups.iter())
        .position(|g| edited.contains(&g.id.as_str()))
        .unwrap_or(groups.len());
    groups.retain(|g| !edited.contains(&g.id.as_str()));
    let made: Vec<Membership> = (left.into_iter())
        .map(|members| Membership {
            id: taji_types::ids::mint("group").to_string(),
            members,
        })
        .collect();
    let ids = made.iter().map(|g| g.id.clone()).collect();
    groups.splice(at..at, made);
    ids
}

/// Shrink the groups to what is held: where an item's held quantity is under
/// what the groups hold, or on the other side, the oldest group's member
/// shrinks first; a member at zero leaves and a group under two members is
/// dropped. Answers whether a group moved.
fn settle(groups: &mut Vec<Membership>, held: &BTreeMap<String, Decimal>) -> bool {
    let before = groups.clone();
    let items: BTreeSet<String> = (groups.iter().flat_map(|g| &g.members))
        .map(|m| m.instrument_id.clone())
        .collect();
    for item in items {
        let net = held.get(&item).copied().unwrap_or_default();
        let held_side =
            |m: &Member| !net.is_zero() && m.qty.is_sign_negative() == net.is_sign_negative();
        let grouped: Decimal = (groups.iter().flat_map(|g| &g.members))
            .filter(|m| m.instrument_id == item && held_side(m))
            .map(|m| m.qty.abs())
            .sum();
        let mut excess = (grouped - net.abs()).max(Decimal::ZERO);
        for m in groups.iter_mut().flat_map(|g| &mut g.members) {
            if m.instrument_id != item {
                continue;
            }
            if !held_side(m) {
                m.qty = Decimal::ZERO;
                continue;
            }
            let cut = excess.min(m.qty.abs());
            excess -= cut;
            m.qty -= if m.qty.is_sign_negative() { -cut } else { cut };
        }
    }
    for g in groups.iter_mut() {
        g.members.retain(|m| !m.qty.is_zero());
    }
    groups.retain(|g| g.members.len() >= 2);
    *groups != before
}

/// `pnl_per_point / net`: dollars per 1.0 of price per unit held.
fn multiplier(p: &Position) -> Option<Decimal> {
    p.pnl_per_point.map(|per_point| per_point / p.net)
}

/// `m` over the rows that hold its members; `None` when fewer than two do,
/// the positions having been read at another instant than the groups.
fn group(m: &Membership, positions: &[Position]) -> Option<PositionGroup> {
    let held: Vec<(&Position, Decimal)> = (m.members.iter())
        .filter_map(|member| {
            let symbol = listed_id(&member.instrument_id);
            (positions.iter())
                .find(|p| p.symbol == symbol)
                .map(|p| (p, member.qty))
        })
        .collect();
    if held.len() < 2 {
        return None;
    }
    let sum = |f: &dyn Fn(&Position, Decimal) -> Option<Decimal>| {
        (held.iter())
            .map(|(p, qty)| f(p, *qty))
            .sum::<Option<Decimal>>()
            .map(|d| d.normalize())
    };
    let cost = sum(&|p, qty| Some(p.basis? * qty * multiplier(p)?));
    let value = sum(&|p, qty| Some(p.mark? * qty * multiplier(p)?));
    let first = Subject::Instrument(Instrument::of_symbol(&held[0].0.symbol)?);
    let recognized = preset(&held);
    Some(PositionGroup {
        id: m.id.clone(),
        underlying: first.underlying().unwrap_or(first).to_string(),
        preset: recognized.map(|(p, _)| p.id.to_string()),
        name: recognized.map_or("Custom", |(p, _)| p.name).to_string(),
        qty: recognized.map(|(_, k)| k),
        members: (held.iter())
            .map(|(p, qty)| GroupMember {
                item: p.item.clone(),
                qty: qty.normalize(),
            })
            .collect(),
        cost,
        value,
        unrealized: value.zip(cost).map(|(v, c)| (v - c).normalize()),
        day_pnl: sum(&|p, qty| Some(p.day_pnl? * qty / p.net)),
        greeks: greeks(&held),
    })
}

/// The preset `held` is copies of; a share member's quantity is counted in
/// the option members' multiplier.
fn preset(held: &[(&Position, Decimal)]) -> Option<(&'static presets::Preset, Decimal)> {
    let per_contract = (held.iter())
        .find(|(p, _)| p.option.is_some())
        .and_then(|(p, _)| multiplier(p));
    let legs = (held.iter())
        .map(|(p, qty)| match Instrument::of_symbol(&p.symbol)? {
            Instrument::Option {
                expiry,
                strike,
                right,
                ..
            } => Some(HeldLeg {
                right: Some(right),
                qty: *qty,
                strike: Some(strike),
                expiry: Some(expiry),
            }),
            Instrument::Equity { .. } => Some(HeldLeg {
                right: None,
                qty: qty / per_contract?,
                strike: None,
                expiry: None,
            }),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    presets::recognize(&legs)
}

/// Each option member's per-share greeks × qty × multiplier; a share
/// member's qty in delta alone.
fn greeks(held: &[(&Position, Decimal)]) -> Option<Greeks> {
    let zero = Greeks {
        delta: Decimal::ZERO,
        gamma: Decimal::ZERO,
        theta: Decimal::ZERO,
        vega: Decimal::ZERO,
        rho: Decimal::ZERO,
    };
    let sum = held.iter().try_fold(zero, |g, (p, qty)| {
        let Some(o) = &p.option else {
            return Some(Greeks {
                delta: g.delta + qty,
                ..g
            });
        };
        let n = qty * multiplier(p)?;
        Some(Greeks {
            delta: g.delta + o.delta? * n,
            gamma: g.gamma + o.gamma? * n,
            theta: g.theta + o.theta? * n,
            vega: g.vega + o.vega? * n,
            rho: g.rho + o.rho? * n,
        })
    })?;
    Some(Greeks {
        delta: sum.delta.normalize(),
        gamma: sum.gamma.normalize(),
        theta: sum.theta.normalize(),
        vega: sum.vega.normalize(),
        rho: sum.rho.normalize(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::HeldOption;
    use taji_brokerage::Member;
    use taji_brokerage::intent::OptionRight;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn call(strike: u32) -> Instrument {
        Instrument::Option {
            root: "SPY".into(),
            expiry: jiff::civil::date(2026, 12, 3),
            strike: Decimal::from(strike),
            right: OptionRight::Call,
        }
    }

    fn greeks(delta: &str, gamma: &str, theta: &str, vega: &str, rho: &str) -> HeldOption {
        HeldOption {
            dte: Some(1),
            provider: None,
            bid: None,
            ask: None,
            iv: None,
            delta: Some(d(delta)),
            gamma: Some(d(gamma)),
            theta: Some(d(theta)),
            vega: Some(d(vega)),
            rho: Some(d(rho)),
            theo: None,
            std_dev: None,
            computed: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        instrument: &Instrument,
        net: &str,
        multiplier: &str,
        basis: Option<&str>,
        mark: Option<&str>,
        day_pnl: Option<&str>,
        option: Option<HeldOption>,
    ) -> Position {
        Position {
            symbol: instrument.id(),
            item: Subject::Instrument(instrument.clone()).to_string(),
            net: d(net),
            basis: basis.map(d),
            venue_held: true,
            unconfirmed: false,
            mark: mark.map(d),
            unrealized: None,
            day_pnl: day_pnl.map(d),
            pct: None,
            ticks: None,
            pnl_per_point: Some(d(net) * d(multiplier)),
            tick: None,
            as_of: None,
            liveness: None,
            desk_id: None,
            owner: None,
            stopped: Decimal::ZERO,
            stops: Vec::new(),
            option,
        }
    }

    /// Long 1 SPY Dec 3 738 call at 2.95, short 1 743 call at 0.95.
    fn vertical() -> Vec<Position> {
        vec![
            row(
                &call(738),
                "1",
                "100",
                Some("2.95"),
                Some("3.40"),
                Some("20"),
                Some(greeks("0.55", "0.04", "-0.30", "0.12", "0.02")),
            ),
            row(
                &call(743),
                "-1",
                "100",
                Some("0.95"),
                Some("1.10"),
                Some("-5"),
                Some(greeks("0.25", "0.03", "-0.20", "0.08", "0.01")),
            ),
        ]
    }

    fn member(id: &str, qty: &str) -> Member {
        Member {
            instrument_id: id.into(),
            qty: d(qty),
        }
    }

    fn group(id: &str, members: Vec<Member>) -> Membership {
        Membership {
            id: id.into(),
            members,
        }
    }

    /// TradeStation's spelling of the vertical's legs.
    fn ts_vertical() -> Membership {
        group(
            "G1",
            vec![
                member("SPY 261203C738", "1"),
                member("SPY 261203C743", "-1"),
            ],
        )
    }

    #[test]
    fn groups_null_until_the_venue_answers_drop_one_under_two_and_call_a_ratio_custom() {
        let read = groups_of(None, &vertical());
        assert_eq!((read.groups, read.ungrouped), (None, None), "no answer yet");

        let rows = vec![vertical().remove(0)];
        let read = groups_of(Some(&[ts_vertical()]), &rows);
        assert_eq!(read.groups, Some(vec![]), "the short leg is not held");
        assert_eq!(read.ungrouped.unwrap().len(), 1, "the long leg left over");

        let rows = vec![
            vertical().remove(0),
            row(
                &call(743),
                "-2",
                "100",
                Some("0.95"),
                Some("1.10"),
                Some("-5"),
                None,
            ),
        ];
        let ratio = group(
            "G3",
            vec![
                member("SPY 261203C738", "1"),
                member("SPY 261203C743", "-2"),
            ],
        );
        let g = &groups_of(Some(&[ratio]), &rows).groups.unwrap()[0];
        assert_eq!(
            (g.preset.as_deref(), g.name.as_str(), g.qty),
            (None, "Custom", None),
            "a one by two ratio"
        );
    }

    #[test]
    fn groups_name_and_price_a_vertical_and_null_a_figure_missing_a_members_input() {
        let read = groups_of(Some(&[ts_vertical()]), &vertical());
        assert_eq!(read.ungrouped, Some(vec![]));
        let groups = read.groups.unwrap();
        assert_eq!(groups.len(), 1);
        let g = &groups[0];
        assert_eq!(g.id, "G1");
        assert_eq!(g.underlying, "equity:SPY");
        assert_eq!(g.preset.as_deref(), Some("bull_call_spread"));
        assert_eq!(g.name, "Bull Call Spread");
        assert_eq!(g.qty, Some(Decimal::ONE));
        assert_eq!(
            g.members,
            vec![
                GroupMember {
                    item: Subject::Instrument(call(738)).to_string(),
                    qty: d("1"),
                },
                GroupMember {
                    item: Subject::Instrument(call(743)).to_string(),
                    qty: d("-1"),
                },
            ]
        );
        // 2.95 × 100 − 0.95 × 100; 3.40 × 100 − 1.10 × 100.
        assert_eq!(g.cost, Some(d("200")));
        assert_eq!(g.value, Some(d("230")));
        assert_eq!(g.unrealized, Some(d("30")));
        assert_eq!(g.day_pnl, Some(d("15")));
        assert_eq!(
            g.greeks,
            Some(Greeks {
                delta: d("30"),
                gamma: d("1"),
                theta: d("-10"),
                vega: d("4"),
                rho: d("1"),
            })
        );

        let mut rows = vertical();
        rows[1].mark = None;
        rows[1].day_pnl = None;
        rows[0].option.as_mut().unwrap().vega = None;
        let g = &groups_of(Some(&[ts_vertical()]), &rows).groups.unwrap()[0];
        assert_eq!(g.cost, Some(d("200")), "every basis is held");
        assert_eq!(
            (g.value, g.unrealized, g.day_pnl),
            (None, None, None),
            "one leg has no mark and no day P&L"
        );
        assert_eq!(g.greeks, None, "one leg has no vega");
    }

    #[test]
    fn groups_price_a_split_position_pro_rata_and_a_share_member_at_its_own_multiplier() {
        let mut rows = vertical();
        rows[0].net = d("3");
        rows[0].pnl_per_point = Some(d("300"));
        rows[0].day_pnl = Some(d("60"));
        rows.push(row(
            &Instrument::Equity {
                symbol: "SPY".into(),
            },
            "50",
            "1",
            Some("680"),
            Some("690"),
            None,
            None,
        ));
        let read = groups_of(Some(&[ts_vertical()]), &rows);
        let g = &read.groups.unwrap()[0];
        assert_eq!(g.cost, Some(d("200")), "one of three long calls");
        assert_eq!(g.day_pnl, Some(d("15")), "one of three long calls");
        assert_eq!(
            read.ungrouped,
            Some(vec![
                GroupMember {
                    item: Subject::Instrument(call(738)).to_string(),
                    qty: d("2"),
                },
                GroupMember {
                    item: "equity:SPY".into(),
                    qty: d("50"),
                },
            ])
        );

        let mut rows = vec![row(
            &Instrument::Equity {
                symbol: "SPY".into(),
            },
            "100",
            "1",
            Some("680"),
            Some("690"),
            Some("10"),
            None,
        )];
        rows.push(row(
            &call(743),
            "-1",
            "100",
            Some("0.95"),
            Some("1.10"),
            Some("-5"),
            Some(greeks("0.25", "0.03", "-0.20", "0.08", "0.01")),
        ));
        let covered = group(
            "G2",
            vec![member("SPY", "100"), member("SPY 261203C743", "-1")],
        );
        let g = &groups_of(Some(&[covered]), &rows).groups.unwrap()[0];
        assert_eq!(g.preset.as_deref(), Some("covered_call"));
        assert_eq!(g.qty, Some(Decimal::ONE), "100 shares to one call");
        assert_eq!(g.cost, Some(d("67905")), "the shares at a multiplier of 1");
        assert_eq!(g.greeks.unwrap().delta, d("75"), "100 shares less 25");
    }

    fn put(strike: u32) -> Instrument {
        Instrument::Option {
            root: "SPY".into(),
            expiry: jiff::civil::date(2026, 12, 3),
            strike: Decimal::from(strike),
            right: OptionRight::Put,
        }
    }

    fn equity(symbol: &str) -> Instrument {
        Instrument::Equity {
            symbol: symbol.into(),
        }
    }

    fn future() -> Instrument {
        Instrument::Future {
            root: "ES".into(),
            year: 2026,
            month: 12,
        }
    }

    /// 3 long 738 calls, 3 short 743, 2 long 748, 2 short 753, a long 700
    /// put, 200 SPY, 100 QQQ and one ES future.
    fn book() -> BTreeMap<String, Decimal> {
        [
            (call(738), "3"),
            (call(743), "-3"),
            (call(748), "2"),
            (call(753), "-2"),
            (put(700), "1"),
            (equity("SPY"), "200"),
            (equity("QQQ"), "100"),
            (future(), "1"),
        ]
        .into_iter()
        .map(|(i, qty)| (i.id(), d(qty)))
        .collect()
    }

    /// `qty` long `low` calls and as many short `high`, by `Position.symbol`.
    fn vert(low: u32, high: u32, qty: &str) -> Vec<Member> {
        vec![
            member(&call(low).id(), qty),
            member(&call(high).id(), &format!("-{qty}")),
        ]
    }

    /// G1 one 738/743 vertical, G2 one 748/753, G3 a 700 put on 100 shares.
    fn three() -> Vec<Membership> {
        vec![
            group("G1", vert(738, 743, "1")),
            group("G2", vert(748, 753, "1")),
            group(
                "G3",
                vec![
                    member(&equity("SPY").id(), "100"),
                    member(&put(700).id(), "1"),
                ],
            ),
        ]
    }

    #[test]
    fn groups_rules_refuse_each_with_its_code() {
        let (groups, held) = (three(), book());
        let create = |members: Vec<Member>| GroupEdit::Create { members };
        let update = |id: &str, members: Vec<Member>| GroupEdit::Update {
            id: id.into(),
            members,
        };
        let merge = |ids: &[&str]| GroupEdit::Merge {
            ids: ids.iter().map(|id| id.to_string()).collect(),
        };
        let c738 = call(738).id();
        let spy = equity("SPY").id();
        for (edit, want) in [
            (create(vert(738, 743, "1")), Ok(())),
            (create(vec![]), Err("bad_ask")),
            (create(vec![member(&c738, "1")]), Err("bad_ask")),
            (create(vert(738, 743, "0.5")), Err("bad_ask")),
            (
                create(vec![member(&c738, "0"), member(&call(743).id(), "-1")]),
                Err("bad_ask"),
            ),
            (update("G1", vec![member(&c738, "1")]), Err("bad_ask")),
            (
                GroupEdit::Split {
                    id: "G1".into(),
                    parts: vec![vec![member(&c738, "1")]],
                },
                Err("bad_ask"),
            ),
            (merge(&["G1"]), Err("bad_ask")),
            (merge(&["G1", "G1"]), Err("bad_ask")),
            (update("G9", vert(738, 743, "1")), Err("no_group")),
            (
                GroupEdit::Split {
                    id: "G9".into(),
                    parts: vec![vert(738, 743, "1")],
                },
                Err("no_group"),
            ),
            (merge(&["G1", "G9"]), Err("no_group")),
            // 2 to 4 distinct members.
            (
                create(
                    [
                        vert(738, 743, "1"),
                        vert(748, 753, "1"),
                        vec![member(&put(700).id(), "1")],
                    ]
                    .concat(),
                ),
                Err("declined"),
            ),
            (
                create(vec![member(&c738, "1"), member(&c738, "1")]),
                Err("declined"),
            ),
            // Held, on the held side, within what no other group holds.
            (
                create(vec![member(&c738, "1"), member(&call(758).id(), "-1")]),
                Err("declined"),
            ),
            (create(vert(743, 748, "1")), Err("declined")),
            (create(vert(738, 743, "3")), Err("declined")),
            (update("G1", vert(738, 743, "3")), Ok(())),
            // One underlying.
            (
                create(vec![
                    member(&spy, "100"),
                    member(&equity("QQQ").id(), "100"),
                ]),
                Err("declined"),
            ),
            // No future, future option, coin or pair.
            (
                create(vec![member(&future().id(), "1"), member(&spy, "100")]),
                Err("declined"),
            ),
            // A merge's union.
            (merge(&["G1", "G2"]), Ok(())),
            (merge(&["G1", "G2", "G3"]), Err("declined")),
        ] {
            let got = check(&groups, &edit, &held)
                .map(|_| ())
                .map_err(|e| e.code().1);
            assert_eq!(got, want, "{edit:?}");
        }
    }

    /// `edit` checked over [`book`] and applied.
    fn applied(groups: &mut Vec<Membership>, edit: &GroupEdit) -> Vec<String> {
        let (edited, left) = check(groups, edit, &book()).unwrap();
        apply(groups, &edited, left)
    }

    #[test]
    fn groups_apply_create_update_split_merge_and_dissolve_under_new_ids() {
        let mut groups = three();
        let ids = applied(
            &mut groups,
            &GroupEdit::Create {
                members: vert(738, 743, "1"),
            },
        );
        assert!(uuid::Uuid::parse_str(&ids[0]).is_ok());
        assert_eq!(groups[3], group(&ids[0], vert(738, 743, "1")));

        // An update keeps the group's place.
        let ids = applied(
            &mut groups,
            &GroupEdit::Update {
                id: "G1".into(),
                members: vert(738, 743, "2"),
            },
        );
        assert_eq!(groups[0], group(&ids[0], vert(738, 743, "2")));

        // What no part names stays one more group.
        let ids = applied(
            &mut groups,
            &GroupEdit::Split {
                id: ids[0].clone(),
                parts: vec![vert(738, 743, "1")],
            },
        );
        assert_eq!(ids.len(), 2);
        assert_eq!(groups[0], group(&ids[0], vert(738, 743, "1")));
        assert_eq!(groups[1], group(&ids[1], vert(738, 743, "1")));

        let ids = applied(&mut groups, &GroupEdit::Merge { ids });
        assert_eq!(groups[0], group(&ids[0], vert(738, 743, "2")));
        assert_eq!(groups.len(), 4);

        let gone = applied(
            &mut groups,
            &GroupEdit::Update {
                id: ids[0].clone(),
                members: vec![],
            },
        );
        assert!(gone.is_empty());
        assert_eq!((groups[0].id.as_str(), groups[1].id.as_str()), ("G2", "G3"));

        // A remainder of one member falls ungrouped.
        let half = vec![
            member(&equity("SPY").id(), "50"),
            member(&put(700).id(), "1"),
        ];
        let ids = applied(
            &mut groups,
            &GroupEdit::Split {
                id: "G3".into(),
                parts: vec![half.clone()],
            },
        );
        assert_eq!(ids.len(), 1);
        assert_eq!(groups[1], group(&ids[0], half));
        assert_eq!(groups.len(), 3);
    }

    #[test]
    fn groups_settle_takes_the_ungrouped_first_then_shrinks_the_oldest() {
        let mut groups = vec![
            group("old", vert(738, 743, "2")),
            group("new", vert(738, 743, "1")),
        ];
        let held = |long: &str, short: &str| {
            BTreeMap::from([(call(738).id(), d(long)), (call(743).id(), d(short))])
        };
        assert!(!settle(&mut groups, &held("4", "-4")));
        assert!(!settle(&mut groups, &held("3", "-3")));
        assert!(settle(&mut groups, &held("2", "-2")));
        assert_eq!(
            groups,
            vec![
                group("old", vert(738, 743, "1")),
                group("new", vert(738, 743, "1")),
            ]
        );
        assert!(settle(&mut groups, &held("1", "-1")));
        assert_eq!(groups, vec![group("new", vert(738, 743, "1"))]);
        // The short leg turned long: the member leaves, the group with it.
        assert!(settle(&mut groups, &held("1", "1")));
        assert!(groups.is_empty());
    }

    /// The store's groups read back keyed by position symbol after each edit it takes; one refused by
    /// the rules, or by a file that would not take it, leaves them as they were.
    #[test]
    fn groups_store_survives_a_reload_and_keeps_its_groups_through_a_refused_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("groups").join("A1.json");
        let mut store = Store::load(path.clone());
        let ids = store
            .regroup(
                &GroupEdit::Create {
                    members: vec![
                        member("SPY 261203C738", "2"),
                        member("SPY 261203C743", "-2"),
                    ],
                },
                &book(),
            )
            .unwrap();
        let read = Store::load(path.clone());
        assert_eq!(read.groups, vec![group(&ids[0], vert(738, 743, "2"))]);

        let refused = store.regroup(
            &GroupEdit::Merge {
                ids: vec![ids[0].clone(), "G9".into()],
            },
            &book(),
        );
        assert_eq!(refused, Err(GroupRefusal::NoGroup("G9".into())));
        assert_eq!(Store::load(path.clone()).groups, read.groups);

        let closed = BTreeMap::from([(call(738).id(), d("1")), (call(743).id(), d("-1"))]);
        assert!(store.settle(&closed));
        assert_eq!(
            Store::load(path.clone()).groups,
            vec![group(&ids[0], vert(738, 743, "1"))]
        );

        std::fs::write(&path, b"{").unwrap();
        assert!(Store::load(path).groups.is_empty());

        // A file where its folder was: the next write fails.
        std::fs::remove_dir_all(dir.path().join("groups")).unwrap();
        std::fs::write(dir.path().join("groups"), b"").unwrap();
        store.groups = three();
        let refused = store.regroup(
            &GroupEdit::Create {
                members: vert(738, 743, "1"),
            },
            &book(),
        );
        assert_eq!(refused.map_err(|e| e.code()), Err((500, "unsaved")));
        assert_eq!(store.groups, three());
    }
}
