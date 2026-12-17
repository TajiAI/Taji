//! A footprint's figures over one slice's rows (Taji's rules): the POC and the value area by
//! [`value_area`], the delta, diagonal imbalances and their stacks. Rows are dense, lowest
//! first, the first and the last the slice's traded range; a row with no trade is 0. `value`
//! holds every print's size, unknown side included; `buy` and `sell` only the sided ones.

use crate::drawings::value_area;

/// The figures' settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ask {
    /// A side flags when it is at least this many times its diagonal.
    pub imbalance: f64,
    /// The least size a flagged cell holds; 0: the slice's mean cell, `Σ(buy + sell) / (2 × rows)`.
    pub min: f64,
    /// The fewest adjacent flagged rows that are a stack.
    pub stack: usize,
    /// The value area's share of the volume.
    pub area: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    pub poc: usize,
    pub value_area: [usize; 2],
    pub volume: f64,
    pub delta: f64,
    pub delta_at: Vec<f64>,
    pub imbalance_buy: Vec<bool>,
    pub imbalance_sell: Vec<bool>,
    /// The length of the stack a row is in, else 0.
    pub stack_buy: Vec<u32>,
    pub stack_sell: Vec<u32>,
    pub stacks_buy: u32,
    pub stacks_sell: u32,
}

/// Dense rows, lowest first, adjacent rows adjacent indexes. None with no volume.
#[must_use]
pub fn figures(buy: &[f64], sell: &[f64], value: &[f64], ask: &Ask) -> Option<Figures> {
    let n = buy.len().min(sell.len()).min(value.len());
    let (buy, sell, value) = (&buy[..n], &sell[..n], &value[..n]);
    let (poc, area) = value_area(value, ask.area)?;
    let (bought, sold): (f64, f64) = (buy.iter().sum(), sell.iter().sum());
    let floor = if ask.min > 0.0 {
        ask.min
    } else {
        (bought + sold) / (2 * n) as f64
    };
    // A cell of 0 never flags: with no sided size the automatic floor is 0 too.
    let flags = |k: usize, side: &[f64], diagonal: Option<f64>| {
        diagonal.is_some_and(|d| side[k] > 0.0 && side[k] >= floor && side[k] >= ask.imbalance * d)
    };
    let imbalance_buy: Vec<bool> = (0..n)
        .map(|k| flags(k, buy, k.checked_sub(1).map(|j| sell[j])))
        .collect();
    let imbalance_sell: Vec<bool> = (0..n)
        .map(|k| flags(k, sell, buy.get(k + 1).copied()))
        .collect();
    let (stack_buy, stacks_buy) = stacks(&imbalance_buy, ask.stack);
    let (stack_sell, stacks_sell) = stacks(&imbalance_sell, ask.stack);
    Some(Figures {
        poc,
        value_area: area,
        volume: value.iter().sum(),
        delta: bought - sold,
        delta_at: buy.iter().zip(sell).map(|(b, s)| b - s).collect(),
        imbalance_buy,
        imbalance_sell,
        stack_buy,
        stack_sell,
        stacks_buy,
        stacks_sell,
    })
}

/// Each maximal run of at least `least` flagged rows: its length at each of its rows, and the runs counted.
fn stacks(flagged: &[bool], least: usize) -> (Vec<u32>, u32) {
    let mut at = vec![0; flagged.len()];
    let mut count = 0;
    let mut k = 0;
    while k < flagged.len() {
        let run = flagged[k..].iter().take_while(|f| **f).count();
        if run > 0 && run >= least {
            at[k..k + run].fill(run as u32);
            count += 1;
        }
        k += run.max(1);
    }
    (at, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASK: Ask = Ask {
        imbalance: 3.0,
        min: 1.0,
        stack: 3,
        area: 0.7,
    };

    fn sided(buy: &[f64], sell: &[f64], ask: &Ask) -> Figures {
        let value: Vec<f64> = buy.iter().zip(sell).map(|(b, s)| b + s).collect();
        figures(buy, sell, &value, ask).unwrap()
    }

    #[test]
    fn the_poc_is_the_busiest_row_the_lowest_on_a_tie() {
        let f = sided(&[1.0, 5.0, 5.0, 1.0], &[1.0, 5.0, 5.0, 1.0], &ASK);
        assert_eq!(f.poc, 1);
        let f = sided(&[1.0, 2.0, 9.0, 1.0], &[1.0, 2.0, 0.0, 1.0], &ASK);
        assert_eq!(f.poc, 2);
        assert!(figures(&[0.0], &[0.0], &[0.0], &ASK).is_none());
    }

    #[test]
    fn a_buy_three_times_the_sell_one_row_down_is_an_imbalance() {
        // Row 1's buy 6 against row 0's sell 2 flags; row 2's buy 5 against row 1's sell 2 does not.
        let f = sided(&[1.0, 6.0, 5.0], &[2.0, 2.0, 4.0], &ASK);
        assert_eq!(f.imbalance_buy, vec![false, true, false]);
        // Row 0's sell 9 against row 1's buy 3 flags.
        let f = sided(&[1.0, 3.0], &[9.0, 1.0], &ASK);
        assert_eq!(f.imbalance_sell, vec![true, false]);
    }

    #[test]
    fn a_cell_whose_diagonal_is_outside_the_range_is_not_compared() {
        // Row 0's buy and row 1's sell have no diagonal row.
        let f = sided(&[50.0, 1.0], &[1.0, 50.0], &ASK);
        assert_eq!(f.imbalance_buy, vec![false, false]);
        assert_eq!(f.imbalance_sell, vec![false, false]);
    }

    #[test]
    fn a_zero_diagonal_inside_the_range_flags_over_the_floor() {
        // Row 1 traded nothing: row 2's buy over a 0 sell flags at 4, not at 1 under a floor of 2.
        let at = |buy: f64| {
            let ask = Ask { min: 2.0, ..ASK };
            sided(&[1.0, 0.0, buy], &[1.0, 0.0, 1.0], &ask).imbalance_buy[2]
        };
        assert!(at(4.0));
        assert!(!at(1.0));
    }

    #[test]
    fn the_automatic_floor_is_the_mean_cell() {
        // Σ(buy + sell) = 24 over 3 rows: the mean cell is 4. Row 1's buy 4 flags, row 2's buy 3 does not,
        // though each is over three times its diagonal sell of 1 and 0.
        let auto = Ask { min: 0.0, ..ASK };
        let f = sided(&[0.0, 4.0, 3.0], &[1.0, 0.0, 16.0], &auto);
        assert_eq!(f.imbalance_buy, vec![false, true, false]);
        // An only-unknown slice has a floor of 0 and flags nothing.
        let f = figures(&[0.0, 0.0], &[0.0, 0.0], &[3.0, 2.0], &auto).unwrap();
        assert_eq!(f.imbalance_buy, vec![false, false]);
        assert_eq!(f.imbalance_sell, vec![false, false]);
    }

    #[test]
    fn three_adjacent_imbalances_are_one_stack() {
        // Buy flags at rows 1-3 (a stack of 3) and 5-6 (two rows, no stack).
        let f = sided(
            &[0.0, 3.0, 3.0, 3.0, 0.0, 3.0, 3.0],
            &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            &ASK,
        );
        assert_eq!(
            f.imbalance_buy,
            vec![false, true, true, true, false, true, true]
        );
        assert_eq!(f.stack_buy, vec![0, 3, 3, 3, 0, 0, 0]);
        assert_eq!(f.stacks_buy, 1);
        assert_eq!((f.stack_sell, f.stacks_sell), (vec![0; 7], 0));
        let f = sided(
            &[0.0, 3.0, 3.0, 3.0, 0.0, 3.0, 3.0],
            &[1.0; 7],
            &Ask { stack: 2, ..ASK },
        );
        assert_eq!((f.stack_buy, f.stacks_buy), (vec![0, 3, 3, 3, 0, 2, 2], 2));
    }

    #[test]
    fn unknown_size_is_in_volume_and_no_delta() {
        let f = figures(&[2.0, 1.0], &[1.0, 3.0], &[3.0, 14.0], &ASK).unwrap();
        assert_eq!(
            (f.volume, f.delta, f.delta_at),
            (17.0, -1.0, vec![1.0, -2.0])
        );
        assert_eq!(f.poc, 1);
    }
}
