//! The program of the personal Paseka plugin `side_hustle`: one C12 `Request` in, one
//! `Response` out: `migrate`, `seed` and the thirteen tools of the manifest (docs/spec.md).
//!
//! The C12 wire types are written here by hand: Paseka's `paseka-contracts` crate is not
//! published, so a plugin outside the Paseka repository cannot depend on its generated types
//! (docs/plugin-dx-notes.md). Only the fields this program reads are typed; the rest of a
//! request is accepted and ignored, so a newer host's extra fields do not break it.

pub mod budget;
pub mod feed;
pub mod fetch;
pub mod flow;
pub mod gig;
pub mod ingest;
pub mod mail;
pub mod net;
pub mod nibwright;
pub mod platforms;
pub mod profiles;
pub mod rate;
pub mod store;
pub mod tools;
pub mod wire;
pub mod words;

use std::path::Path;

use serde_json::json;

use tools::{Ctx, Done, Fail, internal};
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
        Ok(Done { result, events }) => Response::answered(result, events),
        Err(Fail { code, message }) => Response::refused(code, message),
    }
}

fn run(request: &Request) -> Result<Done, Fail> {
    let mut conn = store::open(Path::new(&request.store)).map_err(internal)?;
    let package = Path::new(&request.package);
    match request.op {
        Op::Migrate => {
            let (from, to) = store::migrate(&mut conn, package).map_err(internal)?;
            Ok(Done::only(json!({"from": from, "to": to})))
        }
        Op::Seed => {
            let (platforms, keywords) =
                store::seed(&mut conn, package, request.context.now).map_err(internal)?;
            Ok(Done::only(
                json!({"platforms_added": platforms, "keywords_added": keywords}),
            ))
        }
        Op::Call => {
            let tool = request
                .tool
                .as_deref()
                .ok_or_else(|| tools::invalid("a call names its tool"))?;
            let ctx = Ctx {
                now: request.context.now,
                day: &request.context.day,
                ru: request.context.lang == "ru",
                by_owner: request.face == "client",
                by_host: request.face == "host",
                settings: &request.settings,
                secrets: &request.secrets,
                broker: request.broker.as_deref(),
            };
            let args = request.args.clone().unwrap_or_default();
            tools::call(&mut conn, &ctx, tool, &args)
        }
    }
}
