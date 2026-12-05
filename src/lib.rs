//! The program of the personal Paseka plugin `side_hustle`: one C12 `Request` in, one
//! `Response` out. Version 0.0.1 is the skeleton: `migrate` and `seed` work and every tool
//! answers `unavailable` until the MVP sprint fills it in (docs/spec.md).
//!
//! The C12 wire types are written here by hand: Paseka's `paseka-contracts` crate is not
//! published, so a plugin outside the Paseka repository cannot depend on its generated types
//! (docs/plugin-dx-notes.md). Only the fields this program reads are typed; the rest of a
//! request is accepted and ignored, so a newer host's extra fields do not break it.

pub mod store;
pub mod wire;

use std::path::Path;

use serde_json::{Value, json};

use wire::{Op, Request, Response};

/// The response to one request line.
pub fn handle_line(line: &str) -> Response {
    match serde_json::from_str::<Request>(line) {
        Ok(request) => handle(&request),
        Err(e) => Response::refused("invalid", format!("not a C12 request: {e}")),
    }
}

/// The response to `request`.
pub fn handle(request: &Request) -> Response {
    match run(request) {
        Ok(result) => Response::answered(result),
        Err((code, message)) => Response::refused(code, message),
    }
}

fn run(request: &Request) -> Result<Value, (&'static str, String)> {
    let internal = |e: String| ("internal", e);
    let mut conn = store::open(Path::new(&request.store)).map_err(internal)?;
    let package = Path::new(&request.package);
    match request.op {
        Op::Migrate => {
            let (from, to) = store::migrate(&mut conn, package).map_err(internal)?;
            Ok(json!({"from": from, "to": to}))
        }
        Op::Seed => {
            let (platforms, keywords) =
                store::seed(&mut conn, package, request.context.now).map_err(internal)?;
            Ok(json!({"platforms_added": platforms, "keywords_added": keywords}))
        }
        Op::Call => {
            let tool = request
                .tool
                .as_deref()
                .ok_or_else(|| ("invalid", "a call names its tool".to_owned()))?;
            if store::version(&conn).map_err(internal)? == 0 {
                return Err((
                    "unavailable",
                    "the store is not migrated; enable the plugin again".to_owned(),
                ));
            }
            Err((
                "unavailable",
                format!("{tool} is not implemented in 0.0.1 (the MVP sprint adds it)"),
            ))
        }
    }
}
