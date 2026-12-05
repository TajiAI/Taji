//! `Timeframe::from_word` reads the wire's words (`1m` .. `4h`, `D` `W` `M`
//! `Y`) and no lenient spelling of them.

use taji_types::Timeframe;

#[test]
fn from_word_refuses_the_lenient_spellings() {
    for word in ["1d", "1D", "1H"] {
        assert!(Timeframe::from_word(word).is_none(), "{word}");
    }
}

#[test]
fn from_word_takes_the_wire_words() {
    for word in ["1m", "5m", "15m", "30m", "1h", "4h", "D", "W", "M", "Y"] {
        assert!(Timeframe::from_word(word).is_some(), "{word}");
    }
}
