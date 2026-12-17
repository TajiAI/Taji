//! Tables: grids of text cells the window draws at one of nine positions,
//! in the drawings JSON.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;

use crate::draw::{Align, Size, long};
use crate::text::quote;
use crate::{Color, Out};

words! {
    /// Where a table or card sits on the chart; one table or card each.
    Position {
        TopLeft = "top_left",
        TopCenter = "top_center",
        TopRight = "top_right",
        MiddleLeft = "middle_left",
        MiddleCenter = "middle_center",
        MiddleRight = "middle_right",
        BottomLeft = "bottom_left",
        BottomCenter = "bottom_center",
        BottomRight = "bottom_right",
    }
}

impl Position {
    pub(crate) const ALL: [Position; 9] = [
        Position::TopLeft,
        Position::TopCenter,
        Position::TopRight,
        Position::MiddleLeft,
        Position::MiddleCenter,
        Position::MiddleRight,
        Position::BottomLeft,
        Position::BottomCenter,
        Position::BottomRight,
    ];
}

/// A table made by [`Out::table`]. Keep it in a field to fill its cells on
/// later bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableId(u64);

/// A table's look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableOpts {
    pub bg: Option<Color>,
    /// The frame outside the cells.
    pub frame: Option<Color>,
    /// The frame's width in pixels; 0 draws none.
    pub frame_width: u32,
    /// The lines between cells.
    pub border: Option<Color>,
}

/// One cell: `Cell { text: "RSI".into(), ..Cell::default() }`.
#[derive(Debug, PartialEq)]
pub struct Cell {
    /// Up to 40,960 characters.
    pub text: String,
    pub color: Color,
    pub bg: Option<Color>,
    pub halign: Align,
    /// [`Size::Tiny`] to [`Size::Huge`].
    pub size: Size,
}

taji_ta::clone_fields!(Cell {
    text,
    color,
    bg,
    halign,
    size
});

impl Default for Cell {
    fn default() -> Self {
        Cell {
            text: String::new(),
            color: Color::hex(0x363a45),
            bg: None,
            halign: Align::Center,
            size: Size::Normal,
        }
    }
}

struct Table {
    id: u64,
    columns: usize,
    rows: usize,
    opts: TableOpts,
    /// Row by row.
    cells: Vec<Option<Cell>>,
}

taji_ta::clone_fields!(Table {
    id,
    columns,
    rows,
    opts,
    cells
});

/// The tables by position.
#[derive(Default)]
pub(crate) struct Tables([Option<Table>; 9]);

impl Clone for Tables {
    fn clone(&self) -> Self {
        Tables(self.0.clone())
    }
    fn clone_from(&mut self, source: &Self) {
        for (t, s) in self.0.iter_mut().zip(&source.0) {
            t.clone_from(s);
        }
    }
}

fn color(o: &mut String, c: Option<Color>) {
    match c {
        Some(c) => {
            let _ = write!(o, "\"{c}\"");
        }
        None => o.push_str("null"),
    }
}

impl Tables {
    /// A card placed at `p` drops the table there.
    pub(crate) fn drop_at(&mut self, p: Position) {
        self.0[p as usize] = None;
    }

    fn find(&mut self, t: TableId) -> Option<&mut Table> {
        self.0.iter_mut().flatten().find(|x| x.id == t.0)
    }

    /// The drawings JSON's `tables` array body: tables by position, cells by
    /// row then column.
    pub(crate) fn json(&self, o: &mut String) {
        let held = Position::ALL.iter().zip(&self.0);
        for (k, (p, t)) in held.filter_map(|(p, t)| Some((p, t.as_ref()?))).enumerate() {
            if k > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "{{\"position\":\"{}\",\"columns\":{},\"rows\":{},\"bg\":",
                p.word(),
                t.columns,
                t.rows
            );
            color(o, t.opts.bg);
            o.push_str(",\"frame\":");
            color(o, t.opts.frame);
            let _ = write!(o, ",\"frame_width\":{},\"border\":", t.opts.frame_width);
            color(o, t.opts.border);
            o.push_str(",\"cells\":[");
            let cells = t.cells.iter().enumerate();
            let set = cells.filter_map(|(i, c)| Some((i, c.as_ref()?)));
            for (k, (i, c)) in set.enumerate() {
                if k > 0 {
                    o.push(',');
                }
                let _ = write!(
                    o,
                    "{{\"column\":{},\"row\":{},\"text\":",
                    i % t.columns,
                    i / t.columns
                );
                quote(o, &c.text);
                let _ = write!(o, ",\"color\":\"{}\",\"bg\":", c.color);
                color(o, c.bg);
                let _ = write!(
                    o,
                    ",\"halign\":\"{}\",\"size\":\"{}\"}}",
                    c.halign.word(),
                    c.size.word()
                );
            }
            o.push_str("]}");
        }
    }
}

impl Out<'_> {
    /// A table of `columns` (1 to 20) by `rows` (1 to 100) at `position`,
    /// replacing the table or card there; a replaced table's id then does
    /// nothing. Its cells start empty.
    #[track_caller]
    pub fn table(
        &mut self,
        position: Position,
        columns: usize,
        rows: usize,
        opts: TableOpts,
    ) -> TableId {
        let what = "out.table";
        if !(1..=20).contains(&columns) {
            panic!("{what}: columns {columns} outside 1..20");
        }
        if !(1..=100).contains(&rows) {
            panic!("{what}: rows {rows} outside 1..100");
        }
        let id = self.draw.id();
        self.draw.panels.drop_card(position);
        self.draw.tables.0[position as usize] = Some(Table {
            id,
            columns,
            rows,
            opts,
            cells: vec![None; columns * rows],
        });
        TableId(id)
    }

    /// Sets the cell at `column` and `row`, from 0; nothing when `t` was
    /// replaced or deleted.
    #[track_caller]
    pub fn cell(&mut self, t: TableId, column: usize, row: usize, cell: Cell) {
        let what = "out.cell";
        let Some(t) = self.draw.tables.find(t) else {
            return;
        };
        if column >= t.columns {
            panic!("{what}: column {column} outside 0..{}", t.columns - 1);
        }
        if row >= t.rows {
            panic!("{what}: row {row} outside 0..{}", t.rows - 1);
        }
        long(what, &cell.text);
        if cell.size == Size::Auto {
            panic!("{what}: a cell's size is Size::Tiny to Size::Huge, not Size::Auto");
        }
        t.cells[row * t.columns + column] = Some(cell);
    }

    /// Empties every cell of `t`.
    pub fn clear(&mut self, t: TableId) {
        if let Some(t) = self.draw.tables.find(t) {
            t.cells.iter_mut().for_each(|c| *c = None);
        }
    }

    /// Deletes the table `t`.
    pub fn delete_table(&mut self, t: TableId) {
        for held in &mut self.draw.tables.0 {
            if held.as_ref().is_some_and(|x| x.id == t.0) {
                *held = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::{Script, State, at, drawn, run};
    use crate::rt::CLOSED;
    use crate::rt::tests::{caught, line_of};
    use crate::{Bar, Card, CardValue, Ctx, Out, Unit};
    use alloc::string::ToString;
    use alloc::vec;

    fn cell(text: &str) -> Cell {
        Cell {
            text: text.into(),
            color: Color::hex(0xd1d4dc),
            ..Cell::default()
        }
    }

    fn card() -> Option<Card> {
        Some(Card {
            values: vec![CardValue {
                label: "a".into(),
                value: 1.0,
                unit: Unit::Count,
                signed: false,
            }],
            ..Card::default()
        })
    }

    /// Steps a bar per index from 0 until `S` has run its last; each answer.
    fn answers<S: Script>(n: usize) -> Vec<Option<String>> {
        let mut r = run::<S>();
        (0..n)
            .map(|_| drawn(&mut r, &at(1.0, 1.0, 0), CLOSED))
            .collect()
    }

    struct Shape;
    impl Script for Shape {
        fn next(s: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if ctx.index == 0 {
                let opts = TableOpts {
                    bg: Some(Color::hex(0x1e222d)),
                    ..TableOpts::default()
                };
                let t = out.table(Position::TopRight, 2, 3, opts);
                s.tables = vec![t];
                out.cell(t, 1, 1, cell("96.53"));
                out.cell(t, 0, 0, cell("RSI"));
                out.cell(
                    t,
                    1,
                    0,
                    Cell {
                        text: "a\"b".into(),
                        halign: Align::Left,
                        size: Size::Large,
                        bg: Some(Color::BLACK),
                        ..Cell::default()
                    },
                );
            } else {
                out.cell(s.tables[0], 0, 0, cell("RSI"));
            }
        }
    }

    const TABLE: &str = r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_right","columns":2,"rows":3,"bg":"#1e222d","frame":null,"frame_width":0,"border":null,"cells":[{"column":0,"row":0,"text":"RSI","color":"#d1d4dc","bg":null,"halign":"center","size":"normal"},{"column":1,"row":0,"text":"a\"b","color":"#363a45","bg":"#000000","halign":"left","size":"large"},{"column":1,"row":1,"text":"96.53","color":"#d1d4dc","bg":null,"halign":"center","size":"normal"}]}]}"##;
    const SWAP: [&str; 6] = [
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[{"column":0,"row":0,"text":"x","color":"#d1d4dc","bg":null,"halign":"center","size":"normal"}]}],"cards":[{"position":"top_left","pill":null,"caption":"","estimate":false,"values":[{"label":"a","value":1.0,"unit":"count","signed":false}]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_left","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]},{"position":"top_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_left","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]},{"position":"top_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[{"column":0,"row":0,"text":"fresh","color":"#d1d4dc","bg":null,"halign":"center","size":"normal"}]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[{"column":0,"row":0,"text":"fresh","color":"#d1d4dc","bg":null,"halign":"center","size":"normal"}]}],"cards":[{"position":"top_left","pill":null,"caption":"","estimate":false,"values":[{"label":"a","value":1.0,"unit":"count","signed":false}]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_left","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]},{"position":"top_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_left","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[]}]}"##,
    ];

    #[test]
    fn a_table_answers_its_cells_by_row_then_column() {
        let got = answers::<Shape>(2);
        assert_eq!(got[0].as_deref(), Some(TABLE));
        // Unchanged, it answers nothing, which the host serves as nothing moved.
        assert_eq!(got[1], None);
    }

    struct Swap;
    impl Script for Swap {
        fn next(s: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            let one = TableOpts::default();
            match ctx.index {
                0 => {
                    out.card(Position::TopLeft, card());
                    let old = out.table(Position::TopRight, 1, 1, one);
                    out.cell(old, 0, 0, cell("x"));
                    s.tables = vec![old];
                }
                1 => {
                    out.table(Position::TopLeft, 1, 1, one);
                    let t = out.table(Position::TopRight, 1, 1, one);
                    s.tables.push(t);
                }
                2 => {
                    out.cell(s.tables[0], 0, 0, cell("stale"));
                    out.cell(s.tables[1], 0, 0, cell("fresh"));
                }
                3 => out.card(Position::TopLeft, card()),
                4 => {
                    out.clear(s.tables[1]);
                    out.table(Position::TopLeft, 1, 1, one);
                }
                _ => {
                    out.delete_table(s.tables[1]);
                    out.cell(s.tables[1], 0, 0, cell("gone"));
                }
            }
        }
    }

    #[test]
    fn a_table_and_a_card_at_one_position_replace_each_other_and_a_replaced_handle_does_nothing() {
        let got = answers::<Swap>(6);
        for (k, want) in SWAP.iter().enumerate() {
            assert_eq!(got[k].as_deref(), Some(*want), "step {k}");
        }
    }

    struct Bad;
    impl Script for Bad {
        fn next(_: &mut State, bar: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            let o = TableOpts::default();
            match bar.phase {
                1 => _ = out.table(Position::TopLeft, 21, 1, o), // wide
                2 => _ = out.table(Position::TopLeft, 1, 0, o),  // rows
                3 => {
                    let t = out.table(Position::TopLeft, 2, 1, o);
                    out.cell(t, 2, 0, Cell::default()); // past column
                }
                4 => {
                    let t = out.table(Position::TopLeft, 2, 1, o);
                    out.cell(t, 0, 1, Cell::default()); // past row
                }
                _ => {
                    let t = out.table(Position::TopLeft, 1, 1, o);
                    let auto = Cell {
                        size: Size::Auto,
                        ..Cell::default()
                    };
                    out.cell(t, 0, 0, auto); // size
                }
            }
        }
    }

    #[test]
    fn a_bad_table_or_cell_panics_at_the_callers_line() {
        let src = include_str!("table.rs");
        for (phase, mark, message) in [
            (1, "// wide", "out.table: columns 21 outside 1..20"),
            (2, "// rows", "out.table: rows 0 outside 1..100"),
            (3, "// past column", "out.cell: column 2 outside 0..1"),
            (4, "// past row", "out.cell: row 1 outside 0..0"),
            (
                5,
                "// size",
                "out.cell: a cell's size is Size::Tiny to Size::Huge, not Size::Auto",
            ),
        ] {
            let mut r = run::<Bad>();
            let got = caught(|| _ = r.step(&at(1.0, 1.0, phase), CLOSED));
            assert_eq!(got, (message.to_string(), line_of(src, mark)));
        }
    }
}
