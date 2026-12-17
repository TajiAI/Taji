//! A quarterly future dated off the wall clock, for tests of code that reads
//! it (a one-digit year is this decade's): `quarterly(0)` is the nearest
//! unexpired, `quarterly(1)` the next.

use jiff::civil::{Date, Weekday};

#[derive(Clone, Copy)]
pub struct Quarterly(Date);

pub fn quarterly(n: i32) -> Quarterly {
    let today = taji_types::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date();
    let mut month = Date::new(today.year(), today.month(), 1).unwrap();
    while month.month() % 3 != 0 || Quarterly(month).expiry() < today {
        month = month.checked_add(jiff::Span::new().months(1)).unwrap();
    }
    Quarterly(month.checked_add(jiff::Span::new().months(3 * n)).unwrap())
}

impl Quarterly {
    pub fn year(self) -> u16 {
        u16::try_from(self.0.year()).unwrap()
    }

    pub fn month(self) -> u8 {
        u8::try_from(self.0.month()).unwrap()
    }

    /// `NQZ26`.
    pub fn id(self, root: &str) -> String {
        format!("{root}{}{:02}", self.code(), self.year() % 100)
    }

    /// The venue's own name, `NQZ6`.
    pub fn local(self, root: &str) -> String {
        format!("{root}{}{}", self.code(), self.year() % 10)
    }

    /// `202612`.
    pub fn ym(self) -> String {
        format!("{}{:02}", self.year(), self.month())
    }

    /// The third Friday.
    pub fn expiry(self) -> Date {
        self.0.nth_weekday_of_month(3, Weekday::Friday).unwrap()
    }

    fn code(self) -> char {
        char::from(b"FGHJKMNQUVXZ"[usize::from(self.month()) - 1])
    }
}
