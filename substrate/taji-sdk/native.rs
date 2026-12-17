//! A written indicator built natively, for the parity test
//! (`engine/crates/taji-script/tests/native.rs`, M7i decision 14): a std
//! program over the author's crate (`indicator`) and the SDK built for the
//! host, which runs one [`Run`] as `shim.rs` runs it in the module.
//!
//! stdin, little-endian, each text a `u32` length then UTF-8: the calls the
//! kernel makes before `__setup` (a `u32` count, then each a tag byte: 0
//! `bind_num` name `f64`, 1 `bind_str` name value, 2 `slot` name `i32`
//! `i32`, 3 `place` `i32` name `i32`, 4 `column` entry column `i32` `i32`);
//! the feed row's width (`u32`); the bar count (`u32`); each bar's 8 `f64`;
//! each bar's feed row; the pool's length (`u32`) and its `f64`s. It runs
//! them as one closed history and writes to stdout the results' length
//! (`u32`) and their `f64`s, whether it repaints (a byte), its drawings (a
//! byte, 1 when changed, then the JSON as a text), and its logs' JSON as a
//! text.

use std::io::{Read, Write};

use taji::rt::{ENDS_CLOSED, Run};

type Author = indicator::__TajiIndicator;

struct Input(Vec<u8>, usize);

impl Input {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let bytes = self.0[self.1..self.1 + N].try_into().unwrap();
        self.1 += N;
        bytes
    }
    fn u32(&mut self) -> usize {
        u32::from_le_bytes(self.take()) as usize
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }
    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take())
    }
    fn f64s(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.f64()).collect()
    }
    fn text(&mut self) -> String {
        let n = self.u32();
        let text = String::from_utf8(self.0[self.1..self.1 + n].to_vec()).unwrap();
        self.1 += n;
        text
    }
}

fn main() {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    let mut input = Input(bytes, 0);
    let mut run = Run::<Author>::default();
    for _ in 0..input.u32() {
        match input.take::<1>()[0] {
            0 => {
                let name = input.text();
                run.bind_num(&name, input.f64());
            }
            1 => {
                let (name, value) = (input.text(), input.text());
                run.bind_str(&name, &value);
            }
            2 => {
                let name = input.text();
                run.slot(&name, input.i32(), input.i32());
            }
            3 => {
                let kind = input.i32();
                let name = input.text();
                run.place(kind, &name, input.i32());
            }
            4 => {
                let (entry, column) = (input.text(), input.text());
                run.column(&entry, &column, input.i32(), input.i32());
            }
            tag => panic!("no call {tag}"),
        }
    }
    run.setup();
    let width = input.u32();
    run.row(width);
    let n = input.u32();
    let bars = input.f64s(n * 8);
    let rows = input.f64s(n * width);
    let pooled = input.u32();
    let pool = input.f64s(pooled);
    run.pool(pool.len()).copy_from_slice(&pool);
    run.bars(n).copy_from_slice(&bars);
    run.rows(n).copy_from_slice(&rows);
    run.history(n, ENDS_CLOSED);
    let mut out = Vec::new();
    let results = run.results();
    out.extend((results.len() as u32).to_le_bytes());
    for x in results.iter() {
        out.extend(x.to_le_bytes());
    }
    out.push(u8::from(run.repaints()));
    match run.drawings() {
        Some(json) => {
            out.push(1);
            out.extend((json.len() as u32).to_le_bytes());
            out.extend(json.as_bytes());
        }
        None => out.push(0),
    }
    let logs = run.logs();
    out.extend((logs.len() as u32).to_le_bytes());
    out.extend(logs.as_bytes());
    std::io::stdout().write_all(&out).unwrap();
}
