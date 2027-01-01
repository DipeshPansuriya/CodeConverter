//! For tests of the box: `boxrun <build|run> <source-dir> <ports|-> <program> [args...]`.
//! Prints the boxed program's output after the whole tree has been ended. A
//! program or file of the source is named `./name`.
//!
//! `cargo build -p conv-runner --features review --example boxrun`

use std::error::Error;
use std::path::Path;

use conv_runner::boxed::{Consent, Limits, LockedBox, Mode, Port, cancel_on_signal};
use conv_runner::preflight::dotnet_root;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, source, ports, program, rest @ ..] = &args[..] else {
        return Err("boxrun <build|run> <source-dir> <ports|-> <program> [args...]".into());
    };
    let mode = match mode.as_str() {
        "build" => Mode::Build,
        "run" => Mode::Run {
            ports: ports
                .split(',')
                .map(|p| p.parse().map(Port::unchecked))
                .collect::<Result<_, _>>()?,
        },
        _ => return Err("the mode is build or run".into()),
    };
    let cancel = cancel_on_signal();
    let consent = Consent::from_option(true).ok_or("no consent")?;
    let dotnet = dotnet_root().ok_or("no .NET install")?;
    let boxed = LockedBox::new(consent, Path::new(source), &dotnet)?;
    for left in boxed.not_copied() {
        eprintln!("not copied: {left}");
    }
    // A program of the source is run from the copy.
    let program = match program.strip_prefix("./") {
        Some(name) => boxed.source_dir().join(name),
        None => program.into(),
    };
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let done = boxed.run(&mode, &program, &rest, &[], &Limits::default(), cancel)?;
    print!("{}{}", done.stdout, done.stderr);
    if let Some(why) = done.stopped {
        println!("the run was ended: {why:?}");
    }
    Ok(())
}
