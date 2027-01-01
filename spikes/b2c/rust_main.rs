// The cases of app/Cases.cs, written by hand against the converted classes.
use crate::Classes::*;
use crate::conv_runtime::AppResult;

fn yes(value: bool, then: &str, other: &str) -> String {
    if value { then } else { other }.to_owned()
}

fn base_argument() -> AppResult<String> {
    let id = uuid::Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap_or_default();
    let a = Answer::new(id);
    Ok(format!("{} {} {}", a.CorrelationId()?, a.Source, a.Count))
}

fn base_parameterless() -> AppResult<String> {
    let (a, b) = (Answer::new_2(), Answer::new_2());
    Ok(format!(
        "{} {} {} {} {}",
        a.Source,
        a.Count,
        yes(a.CorrelationId()?.is_nil(), "empty", "made"),
        yes(a.CorrelationId()? == b.CorrelationId()?, "shared", "own"),
        yes(a.CorrelationId()? == a.CorrelationId()?, "kept", "lost"),
    ))
}

fn inherited_defaults() -> AppResult<String> {
    let b = Crate::new();
    Ok(format!("{} {} {} {} {}", b.Name, b.Size, yes(b.Open, "yes", "no"), b.Visits, b.Depth))
}

fn inherited_methods() -> AppResult<String> {
    let mut b = Crate::new_2("crate".to_owned());
    b.Visit(2)?;
    b.Visit(b.Depth)?;
    b.Show()
}

fn inherited_change() -> AppResult<String> {
    let mut b = Crate::new();
    b.Visit(4)?;
    b.Visit(5)?;
    Ok(format!("{} {} {}", b.Visits, b.Label()?, b.Describe("again".to_owned())?))
}

fn three_levels() -> AppResult<String> {
    Leaf::new(3).Show()
}

fn overridden() -> AppResult<String> {
    let s = Square::new();
    Ok(format!("{} {}", s.Sides()?, s.Kind()?))
}

fn virtual_kept() -> AppResult<String> {
    let s = Sale::new();
    Ok(format!("{} {} {}", s.Twice()?, s.Four()?, s.Net()?))
}

fn words() -> AppResult<String> {
    Note::new().ToString()
}

fn main() {
    let cases: [(&str, fn() -> AppResult<String>); 9] = [
        ("BaseArgument", base_argument),
        ("BaseParameterless", base_parameterless),
        ("InheritedDefaults", inherited_defaults),
        ("InheritedMethods", inherited_methods),
        ("InheritedChange", inherited_change),
        ("ThreeLevels", three_levels),
        ("Overridden", overridden),
        ("VirtualKept", virtual_kept),
        ("Words", words),
    ];
    for (name, case) in cases {
        match std::panic::catch_unwind(case) {
            Ok(Ok(said)) => println!("{name}\t{said}"),
            _ => println!("{name}\tnot built"),
        }
    }
}
