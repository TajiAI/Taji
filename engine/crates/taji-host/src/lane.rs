//! Whether this system may arm a strategy by hand (a live account, or
//! approvals on): only where an armed program's lane, its standard input and
//! output, is proven closed to the user's other programs, which no system is yet.

/// `Ok` where by-hand arming is open; else the sentence that keeps it closed.
///
/// # Errors
/// On every system today.
pub fn live() -> Result<(), &'static str> {
    Err(CLOSED)
}

#[cfg(target_os = "linux")]
const CLOSED: &str = "Arming by hand (a live account, or approvals on) is closed on this system: an armed program's lane is a pipe that another program running as you can open by path and write into.";

#[cfg(not(target_os = "linux"))]
const CLOSED: &str = "Arming by hand (a live account, or approvals on) is closed on this system: Taji has not yet shown here that another program running as you cannot open an armed program's lane.";

#[cfg(test)]
mod tests {
    #[test]
    fn live_arming_is_closed_where_the_lane_is_unproven() {
        let why = super::live().expect_err("no system has proven its lane unopenable by path");
        assert!(why.ends_with('.') && why.len() > 40, "{why}");
    }
}
