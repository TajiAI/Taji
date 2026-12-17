use taji::*;

#[derive(Clone)]
pub struct VolumeSpike {
    average: ta::Sma,
    multiple: f64,
    volume: Plot,
}

impl Indicator for VolumeSpike {
    const NAME: &'static str = "Volume spike";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let multiple = d.float("multiple", 2.0);
        d.min(0.1);
        let volume = d.plot("volume", Kind::Columns);
        d.title(volume, "Volume");
        d.unit(volume, Unit::Shares);
        d.palette(volume, &[Color::GRAY, Color::ORANGE]);
        VolumeSpike {
            average: ta::Sma::new(20),
            multiple,
            volume,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let average = self.average.next(bar.volume);
        out.set(self.volume, bar.volume);
        out.paint(self.volume, if bar.volume > self.multiple * average { 1 } else { 0 });
    }
}

taji::export!(VolumeSpike);
