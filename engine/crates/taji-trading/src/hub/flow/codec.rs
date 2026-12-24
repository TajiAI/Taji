//! A segment's body: its rows as one array per field, the whole zstd level 3.
//! `[1u8 version][n: u32 LE]`, then each field's `n` little-endian values in turn:
//! a book row's `((ts_ms - from_ms) << 1) | bid` as `i64`, `price`, `size`, `peak` as
//! `i128`, `count` as `i64` (−1 null); a print's `ts_event`, `ts_init` as `i64`, `price`,
//! `size` as `i128`, `side` as `i8`. A body that does not decode is an error, never skipped.

use taji_brokerage::DataProduct;

const VERSION: u8 = 1;
const LEVEL: i32 = 3;

/// A level's state at a bucket's close. Mantissas at the `depth` schema's own price and size scales.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delta {
    pub ts_ms: i64,
    pub bid: bool,
    pub price: i128,
    pub size: i128,
    pub peak: i128,
    pub count: Option<i64>,
}

/// One print: instants in ns, mantissas at the `trades` schema's scales, `side` 1, -1 or 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Print {
    pub ts_event: i64,
    pub ts_init: i64,
    pub price: i128,
    pub size: i128,
    pub side: i8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Book(Vec<Delta>),
    Key(Vec<Delta>),
    Prints(Vec<Print>),
}

/// `body`'s bytes, its book rows' instants kept from `from_ms`.
#[must_use]
pub fn encode(body: &Body, from_ms: i64) -> Vec<u8> {
    let mut raw = vec![VERSION];
    match body {
        Body::Book(rows) | Body::Key(rows) => {
            raw.reserve(rows.len() * 64);
            put_n(&mut raw, rows.len());
            for r in rows {
                raw.extend_from_slice(
                    &(((r.ts_ms - from_ms) << 1) | i64::from(r.bid)).to_le_bytes(),
                );
            }
            for r in rows {
                raw.extend_from_slice(&r.price.to_le_bytes());
            }
            for r in rows {
                raw.extend_from_slice(&r.size.to_le_bytes());
            }
            for r in rows {
                raw.extend_from_slice(&r.peak.to_le_bytes());
            }
            for r in rows {
                raw.extend_from_slice(&r.count.unwrap_or(-1).to_le_bytes());
            }
        }
        Body::Prints(prints) => {
            raw.reserve(prints.len() * 49);
            put_n(&mut raw, prints.len());
            for p in prints {
                raw.extend_from_slice(&p.ts_event.to_le_bytes());
            }
            for p in prints {
                raw.extend_from_slice(&p.ts_init.to_le_bytes());
            }
            for p in prints {
                raw.extend_from_slice(&p.price.to_le_bytes());
            }
            for p in prints {
                raw.extend_from_slice(&p.size.to_le_bytes());
            }
            for p in prints {
                raw.extend_from_slice(&p.side.to_le_bytes());
            }
        }
    }
    zstd::bulk::compress(&raw, LEVEL).expect("zstd compresses any bytes in memory")
}

fn put_n(raw: &mut Vec<u8>, n: usize) {
    let n = u32::try_from(n).expect("a segment holds under 2^32 rows");
    raw.extend_from_slice(&n.to_le_bytes());
}

/// The body sealed at `from_ms` under `tier_ms` of `product`: a `depth` keyframe at tier 0, its book rows at a tier; `trades` prints.
pub fn decode(
    bytes: &[u8],
    from_ms: i64,
    tier_ms: i64,
    product: DataProduct,
) -> Result<Body, String> {
    let raw = zstd::decode_all(bytes).map_err(|e| format!("flow body: {e}"))?;
    let (&version, rest) = raw.split_first().ok_or("flow body: empty")?;
    if version != VERSION {
        return Err(format!("flow body: version {version}"));
    }
    let (n, rest) = rest
        .split_first_chunk::<4>()
        .ok_or("flow body: no row count")?;
    let n = u32::from_le_bytes(*n) as usize;
    let width = match product {
        DataProduct::Depth => 8 + 16 * 3 + 8,
        DataProduct::Trades => 8 * 2 + 16 * 2 + 1,
        other => return Err(format!("flow body: no {other:?} segments")),
    };
    if n.checked_mul(width) != Some(rest.len()) {
        return Err(format!(
            "flow body: {} bytes for {n} rows of {width}",
            rest.len()
        ));
    }
    let mut at = Cursor { rest };
    if product == DataProduct::Trades {
        let ts_event = at.column(n, i64::from_le_bytes);
        let ts_init = at.column(n, i64::from_le_bytes);
        let price = at.column(n, i128::from_le_bytes);
        let size = at.column(n, i128::from_le_bytes);
        let side = at.column(n, i8::from_le_bytes);
        return Ok(Body::Prints(
            (0..n)
                .map(|i| Print {
                    ts_event: ts_event[i],
                    ts_init: ts_init[i],
                    price: price[i],
                    size: size[i],
                    side: side[i],
                })
                .collect(),
        ));
    }
    let ts = at.column(n, i64::from_le_bytes);
    let price = at.column(n, i128::from_le_bytes);
    let size = at.column(n, i128::from_le_bytes);
    let peak = at.column(n, i128::from_le_bytes);
    let count = at.column(n, i64::from_le_bytes);
    let rows = (0..n)
        .map(|i| Delta {
            ts_ms: from_ms + (ts[i] >> 1),
            bid: ts[i] & 1 == 1,
            price: price[i],
            size: size[i],
            peak: peak[i],
            count: (count[i] >= 0).then_some(count[i]),
        })
        .collect();
    Ok(if tier_ms == 0 {
        Body::Key(rows)
    } else {
        Body::Book(rows)
    })
}

/// The arrays after the header, read in turn; the caller has checked their length.
struct Cursor<'a> {
    rest: &'a [u8],
}

impl Cursor<'_> {
    fn column<const W: usize, T>(&mut self, n: usize, of: fn([u8; W]) -> T) -> Vec<T> {
        let (head, rest) = self.rest.split_at(n * W);
        self.rest = rest;
        head.as_chunks::<W>().0.iter().map(|c| of(*c)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: i64 = 1_765_000_000_000;

    fn deltas() -> Vec<Delta> {
        vec![
            Delta {
                ts_ms: FROM,
                bid: true,
                price: 1_000_123_400_000_000,
                size: 25_000_000_000,
                peak: 30_000_000_000,
                count: Some(3),
            },
            Delta {
                ts_ms: FROM + 59_900,
                bid: false,
                price: -5,
                size: 0,
                peak: i128::MAX,
                count: None,
            },
        ]
    }

    /// A body decodes to what was encoded; bytes that are no such body, or a
    /// product with none, are an error.
    #[test]
    fn a_body_round_trips_and_bytes_of_none_are_an_error() {
        let prints = vec![
            Print {
                ts_event: FROM * 1_000_000 + 7,
                ts_init: FROM * 1_000_000 + 9,
                price: 1_234_500_000_000,
                size: 1,
                side: -1,
            },
            Print {
                ts_event: i64::MIN,
                ts_init: i64::MAX,
                price: i128::MIN,
                size: 0,
                side: 0,
            },
        ];
        for (body, tier, product) in [
            (Body::Book(deltas()), 100, DataProduct::Depth),
            (Body::Book(Vec::new()), 1_000, DataProduct::Depth),
            (
                Body::Key(vec![Delta {
                    peak: 25_000_000_000,
                    ..deltas()[0].clone()
                }]),
                0,
                DataProduct::Depth,
            ),
            (Body::Prints(prints), 0, DataProduct::Trades),
        ] {
            let bytes = encode(&body, FROM);
            assert_eq!(decode(&bytes, FROM, tier, product), Ok(body));
        }

        let bytes = encode(&Body::Book(deltas()), FROM);
        let raw = zstd::decode_all(bytes.as_slice()).unwrap();
        let mut short = raw.clone();
        short.pop();
        let mut long = raw.clone();
        long.push(0);
        let mut version = raw;
        version[0] = 2;
        for (case, bad) in [
            ("not zstd", b"not zstd".to_vec()),
            ("short", zstd::encode_all(&short[..], 3).unwrap()),
            ("long", zstd::encode_all(&long[..], 3).unwrap()),
            ("version", zstd::encode_all(&version[..], 3).unwrap()),
        ] {
            assert!(
                decode(&bad, FROM, 100, DataProduct::Depth).is_err(),
                "{case}"
            );
        }
        assert!(decode(&bytes, FROM, 100, DataProduct::Bars).is_err());
    }
}
