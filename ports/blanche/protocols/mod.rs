/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::future::Future;
use std::pin::Pin;

use ::servo::protocol_handler::{NetworkError, ProtocolRegistry, Request, Response};

mod resource;
mod servo;
mod urlinfo;

/// Creates a [`ProtocolRegistry`] with all of blanche's custom protocol handlers.
pub(crate) fn protocol_registry() -> ProtocolRegistry {
    let mut registry = ProtocolRegistry::default();
    let _ = registry.register("urlinfo", urlinfo::UrlInfoProtocolHander::default());
    let _ = registry.register("servo", servo::ServoProtocolHandler::default());
    let _ = registry.register("resource", resource::ResourceProtocolHandler::default());
    registry
}

/// Internal documents and their assets are read directly, never through a redirect chain.
fn is_direct_read(request: &Request) -> bool {
    request.method.as_str() == "GET" &&
        request.body.is_none() &&
        request.redirect_count == 0 &&
        request.url_list.len() == 1
}

fn denied() -> Pin<Box<dyn Future<Output = Response> + Send>> {
    Box::pin(std::future::ready(Response::network_error(
        NetworkError::ResourceLoadError("Internal resource unavailable".to_owned()),
    )))
}
