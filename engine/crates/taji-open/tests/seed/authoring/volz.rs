use taji::*;
use alloc::collections::VecDeque;

#[derive(Clone)]
pub struct Volz {
    win: VecDeque<f64>,
    n: usize,
    z: Plot,
    spike: Plot,
}

impl Indicator for Volz {
    const NAME: &'static str = "volz_rs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let z = d.plot("z", Kind::Line);
        d.levels("level", &[3.0]);
        let spike = d.plot("spike", Kind::Marker(Shape::TriangleUp, At::Above));
        Volz { win: VecDeque::new(), n: 50, z, spike }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.win.push_back(bar.volume);
        if self.win.len() > self.n {
            self.win.pop_front();
        }
        let mut zv = NA;
        if self.win.len() == self.n {
            let nf = self.n as f64;
            let mut s = 0.0;
            for v in self.win.iter() {
                s += *v;
            }
            let mean = s / nf;
            let mut q = 0.0;
            for v in self.win.iter() {
                let e = *v - mean;
                q += e * e;
            }
            let sd = (q / nf).sqrt();
            zv = if sd == 0.0 { 0.0 } else { (bar.volume - mean) / sd };
        }
        out.set(self.z, zv);
        out.set(self.spike, if zv > 3.0 { zv } else { NA });
    }
}

taji::export!(Volz);
