// The same values as judge-json/Program.cs, through the writer every answer uses.
use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use serde::Serialize;

#[derive(Serialize, Clone, Copy)]
#[serde(into = "i32")]
enum Colour {
    Red,
    Blue,
}
impl From<Colour> for i32 {
    fn from(c: Colour) -> i32 {
        match c {
            Colour::Red => 0,
            Colour::Blue => 5,
        }
    }
}
#[derive(Serialize)]
enum Size {
    Large,
}
#[derive(Serialize)]
struct Row {
    name: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: DateTime<Utc>,
    ratio: Option<f32>,
    price: rust_decimal::Decimal,
    score: f64,
    tags: Vec<Option<String>>,
    colour: Option<Colour>,
    next: Option<Box<Row>>,
}

fn say<T: Serialize>(name: impl std::fmt::Display, value: T) {
    match crate::conv_runtime::net_json::to_vec(&value) {
        Ok(bytes) => println!("{name}\t{}", String::from_utf8_lossy(&bytes)),
        Err(e) => println!("{name}\t{e}"),
    }
}

fn main() {
    for start in (0..=0x10FFFF_u32).step_by(512) {
        let text: String = (start..start + 512).filter_map(char::from_u32).collect();
        say(format!("units{start:X}"), text);
    }
    say("ascii", "plain text");
    say("html", "<a href='x'>&+</a>");
    say("quotes", "say \"no\" \\ a/b `c`");
    say("controls", "\0\u{8}\t\n\u{c}\r\u{1f}\u{7f}");
    say("latin", "é ñ ü ß Ω ж 漢字 ગુજરાતી");
    say("emoji", "😀👨\u{200d}👩\u{200d}👧 𝔸");
    say("spaces", "\u{a0}\u{2028}\u{2029}\u{3000}\u{feff}\u{200b}\u{e000}\u{ffff}");
    say("empty", "");
    say("char", 'é');

    let day = Utc.with_ymd_and_hms(2024, 3, 5, 7, 8, 9).unwrap();
    let ticks: [i64; 11] = [0, 1_000_000, 1_200_000, 1_230_000, 1_234_000, 1_234_500, 1_234_560, 1_234_567, 10, 1_000, 9_999_990];
    let ticked = |t: i64| TimeDelta::nanoseconds(t * 100);
    let east = FixedOffset::east_opt(19800).unwrap();
    for t in ticks {
        say(format!("utc{t}"), day + ticked(t));
    }
    for t in ticks {
        say(format!("offset{t}"), east.with_ymd_and_hms(2024, 3, 5, 7, 8, 9).unwrap() + ticked(t));
    }
    say("offsetZero", FixedOffset::east_opt(0).unwrap().with_ymd_and_hms(2024, 3, 5, 7, 8, 9).unwrap());
    say("offsetBelow", FixedOffset::west_opt(28800).unwrap().with_ymd_and_hms(1969, 12, 31, 23, 59, 59).unwrap());
    say("first", Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).unwrap());
    say("date", NaiveDate::from_ymd_opt(2024, 3, 5).unwrap());
    say("dateEarly", NaiveDate::from_ymd_opt(33, 1, 2).unwrap());
    let clock = NaiveTime::from_hms_opt(7, 8, 9).unwrap();
    for t in ticks {
        say(format!("time{t}"), clock + ticked(t));
    }
    say("midnight", NaiveTime::from_hms_opt(0, 0, 0).unwrap());

    for d in ["0", "1", "1.0", "1.50", "0.00", "-12.340", "0.0000001", "79228162514264337593543950335", "12345678901234.5678"] {
        say(format!("decimal{d}"), d.parse::<rust_decimal::Decimal>().unwrap());
    }
    let doubles: [f64; 26] = [0.0, -0.0, 1.0, -1.0, 1.5, 0.1, 100.0, 1e14, 1e15, 1e16, 1e17, 1e20, 1e21, 1e300, 1e-4, 1e-5, 1e-6, 1e-7,
        123456.789, 1234567890123456.7, 12345678901234568.0, 1.0 / 3.0, f64::from_bits(1), f64::MAX, f64::MIN, 0.00001234];
    for d in doubles {
        say(format!("double{:X}", d.to_bits()), d);
    }
    let floats: [f32; 14] = [0.0, 1.0, 1.5, 0.1, 1e6, 1e7, 1e8, 1e9, 1e10, 1e-4, 1e-5, 123456.78, 16777216.0, f32::MAX];
    for f in floats {
        say(format!("float{:X}", f.to_bits()), f);
    }
    say("long", i64::MAX);
    say("ulong", u64::MAX);
    say("min", i32::MIN);
    say("bool", true);
    say("guid", uuid::Uuid::parse_str("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap());
    say("enumNumber", Colour::Blue);
    say("enumName", Size::Large);
    say("keys", HashMap::from([("Upper Key <é>", 1)]));
    say("keyNumber", HashMap::from([(-7, None::<String>)]));
    say("emptyMap", HashMap::<String, i32>::new());
    say("list", vec![day + ticked(1_200_000), day]);
    say("mapDates", HashMap::from([("a", Some(day.fixed_offset() + ticked(50)))]));
    let two = Row { name: None, created_at: day, ratio: Some(1.5), price: "0".parse().unwrap(), score: -0.5, tags: vec![], colour: Some(Colour::Red), next: None };
    say("row", Row { name: None, created_at: day + ticked(1_200_000), ratio: None, price: "2.50".parse().unwrap(), score: 3.0,
        tags: vec![None, Some("é".to_owned())], colour: None, next: Some(Box::new(two)) });
    say("nothing", None::<String>);
}
