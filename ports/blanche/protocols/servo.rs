/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Loads resources using a mapping from well-known shortcuts to resource: urls.
//! Recognized shortcuts:
//! - servo:default-user-agent
//! - servo:experimental-preferences
//! - servo:config
//! - servo:newtab
//! - servo:preferences

use std::future::Future;
use std::pin::Pin;

use headers::{ContentType, HeaderMapExt};
use servo::UserAgentPlatform;
use servo::protocol_handler::{
    Destination, DoneChannel, FetchContext, ProtocolHandler, Request, RequestMode,
    ResourceFetchTiming, Response, ResponseBody,
};

use crate::prefs::EXPERIMENTAL_PREFS;
use crate::protocols::resource::ResourceProtocolHandler;

#[derive(Default)]
pub struct ServoProtocolHandler {}

impl ProtocolHandler for ServoProtocolHandler {
    fn privileged_paths(&self) -> &'static [&'static str] {
        &["config", "preferences"]
    }

    fn unprivileged_document_paths(&self) -> &'static [&'static str] {
        &["newtab", "license"]
    }

    fn is_fetchable(&self) -> bool {
        true
    }

    fn allows_request(&self, request: &Request, context: &FetchContext) -> bool {
        if !super::is_direct_read(request) {
            return false;
        }
        match request.current_url().as_str_without_fragment() {
            "servo:config" | "servo:preferences" | "servo:newtab" | "servo:license" => {
                request.mode == RequestMode::Navigate &&
                    request.destination == Destination::Document &&
                    !request.require_network_client
            },
            "servo:experimental-preferences" | "servo:default-user-agent" => {
                request.destination == Destination::None &&
                    context
                        .internal_document_url(request)
                        .is_some_and(|url| url.as_str_without_fragment() == "servo:preferences")
            },
            _ => false,
        }
    }

    fn load(
        &self,
        request: &mut Request,
        done_chan: &mut DoneChannel,
        context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send>> {
        if !self.allows_request(request, context) {
            return super::denied();
        }
        let url = request.current_url();
        if request.mode == RequestMode::Navigate {
            let path = match url.as_str_without_fragment() {
                "servo:config" => "/config.html",
                "servo:preferences" => "/preferences.html",
                "servo:newtab" => "/newtab.html",
                "servo:license" => "/license.html",
                _ => return super::denied(),
            };
            return ResourceProtocolHandler::response_for_path(request, done_chan, context, path);
        }
        let body = match url.as_str_without_fragment() {
            "servo:experimental-preferences" => serde_json::json!(EXPERIMENTAL_PREFS),
            "servo:default-user-agent" => {
                serde_json::json!(UserAgentPlatform::default().to_user_agent_string())
            },
            _ => return super::denied(),
        };
        json_response(request, body.to_string())
    }
}

fn json_response(
    request: &Request,
    body: String,
) -> Pin<Box<dyn Future<Output = Response> + Send>> {
    let mut response = Response::new(
        request.current_url(),
        ResourceFetchTiming::new(request.timing_type()),
    );
    response.headers.typed_insert(ContentType::json());
    *response.body.lock() = ResponseBody::Done(body.into_bytes());
    Box::pin(std::future::ready(response))
}
