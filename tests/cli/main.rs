//! Black-box suite for the actual Cargo-built CLI. The same test-only executable
//! also speaks the local provider protocols and MCP, without shipping a test binary.
use lab::*;
use serde_json::{Value as V, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    thread,
};
mod desktop;
mod fixture;
mod github;
mod lab;
mod rpc;

struct Case {
    name: &'static str,
    suite: &'static str,
    run: fn(&Lab),
}

macro_rules! cases {
    ($suite:ident: $($name:ident),+ $(,)?) => {
        pub(super) const CASES: &[Case] = &[
            $(Case {
                name: concat!(stringify!($suite), "::", stringify!($name)),
                suite: stringify!($suite),
                run: $name,
            }),+
        ];
    }
}

mod contract;
mod hc;
mod local;
mod options;
mod store;

fn main() {
    let exe = env::args().next().unwrap();
    let name = Path::new(&exe).file_stem().unwrap().to_str().unwrap();
    if name == "hc" {
        // The local look tests drive the captured opening by hand.
        match env::args().nth(1).as_deref() {
            Some("run")=>println!("{}",json!({"address":"fixture-look"})),
            Some("get")=>println!("null"),
            _=>std::process::exit(1),
        }
        return;
    }
    if name == "gh" {
        return github::serve();
    }
    if fixture::PROVIDERS.contains(&name) {
        return fixture::agent(name);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    if desktop::handle(&args) {
        return;
    }
    match args.first().map(String::as_str) {
        Some("--soak") => return hc::soak(&Lab::new("hc"), args[1].parse().unwrap()),
        Some("--fixture-mcp") => return fixture::mcp(false),
        Some("--fixture-sleep") => return thread::sleep(std::time::Duration::from_secs(120)),
        Some("--fixture-stall") => return fixture::mcp(true),
        _ => {}
    }
    if args.iter().any(|a| a == "--ignored") {
        return;
    }
    let list = args.iter().any(|a| a == "--list");
    let exact = args.iter().any(|a| a == "--exact");
    let mut skip = vec![];
    let mut filters = vec![];
    let mut threads = 4;
    let mut args = args.iter();
    while let Some(s) = args.next() {
        match s.as_str() {
            "--skip" => skip.push(args.next().expect("missing test name")),
            "--test-threads" => threads = args.next().unwrap().parse().unwrap(),
            _ if s.starts_with("--test-threads=") => {
                threads = s["--test-threads=".len()..].parse().unwrap()
            }
            "--format" | "--color" => {
                args.next();
            }
            _ if !s.starts_with('-') => filters.push(s),
            _ => {}
        }
    }
    let matches = |name: &str, pattern: &String| {
        if exact {
            name == pattern
        } else {
            name.contains(pattern)
        }
    };
    let all = [
        store::CASES,
        local::CASES,
        options::CASES,
        contract::CASES,
        hc::CASES,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let selected = all
        .iter()
        .copied()
        .filter(|case| {
            (filters.is_empty() || filters.iter().any(|s| matches(case.name, s)))
                && !skip.iter().any(|s| matches(case.name, s))
        })
        .collect::<Vec<_>>();
    if list {
        for case in &selected {
            println!("{}: test", case.name);
        }
        return;
    }
    println!("running {} tests", selected.len());
    let mut failed = vec![];
    for group in selected.chunks(threads.max(1)) {
        thread::scope(|scope| {
            let jobs = group
                .iter()
                .map(|case| {
                    (
                        case.name,
                        scope.spawn(move || {
                            let t = Lab::new(case.suite);
                            (case.run)(&t);
                        }),
                    )
                })
                .collect::<Vec<_>>();
            for (name, job) in jobs {
                match job.join() {
                    Ok(()) => {
                        println!("test {name} ... ok");
                    }
                    Err(_) => {
                        failed.push(name);
                        eprintln!("test {name} ... FAILED");
                    }
                }
            }
        });
    }
    assert!(failed.is_empty(), "failed tests: {failed:?}");
    println!("test result: ok. {} passed; 0 failed", selected.len());
}
