/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Serves packaged files from the resource_protocol directory, or from the
//! embedded resource table on Android for the shell's internal documents.

use std::future::Future;
use std::io::BufReader;
use std::pin::Pin;

use headers::{ContentType, HeaderMapExt};
use servo::protocol_handler::{
    Destination, DoneChannel, FILE_CHUNK_SIZE, FetchContext, NetworkError, ProtocolHandler,
    RelativePos, Request, ResourceFetchTiming, Response, ResponseBody,
};
use tokio::sync::mpsc::unbounded_channel;

#[derive(Default)]
pub struct ResourceProtocolHandler {}

impl ResourceProtocolHandler {
    pub fn response_for_path(
        request: &mut Request,
        done_chan: &mut DoneChannel,
        context: &FetchContext,
        path: &str,
    ) -> Pin<Box<dyn Future<Output = Response> + Send>> {
        if path.contains("..") || !path.starts_with("/") {
            return Box::pin(std::future::ready(Response::network_error(
                NetworkError::ResourceLoadError("Invalid path".to_owned()),
            )));
        }

        let path = if let Some(path) = path.strip_prefix("/") {
            path
        } else {
            return Box::pin(std::future::ready(Response::network_error(
                NetworkError::ResourceLoadError("Invalid path".to_owned()),
            )));
        };

        let response = if let Some(file) = crate::resources::open_resource_protocol_file(path) {
            let mut response = Response::new(
                request.current_url(),
                ResourceFetchTiming::new(request.timing_type()),
            );
            let reader = BufReader::with_capacity(FILE_CHUNK_SIZE, file);

            // Set Content-Type header.
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            response.headers.typed_insert(ContentType::from(mime));

            // Setup channel to receive cross-thread messages about the file fetch
            // operation.
            let (mut done_sender, done_receiver) = unbounded_channel();
            *done_chan = Some((done_sender.clone(), done_receiver));

            *response.body.lock() = ResponseBody::Receiving(vec![]);

            context.filemanager.fetch_file_in_chunks(
                &mut done_sender,
                reader,
                response.body.clone(),
                context.cancellation_listener.clone(),
                RelativePos::full_range(),
            );

            response
        } else {
            Response::network_error(NetworkError::ResourceLoadError("Invalid path".to_owned()))
        };

        Box::pin(std::future::ready(response))
    }
}

impl ProtocolHandler for ResourceProtocolHandler {
    fn allows_request(&self, request: &Request, context: &FetchContext) -> bool {
        super::is_direct_read(request) &&
            allows_asset(
                context
                    .internal_document_url(request)
                    .as_ref()
                    .map(|url| url.as_str_without_fragment()),
                request.current_url().as_str_without_fragment(),
                request.destination,
            )
    }

    fn load(
        &self,
        request: &mut Request,
        done_chan: &mut DoneChannel,
        context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send>> {
        let url = request.current_url();
        if !self.allows_request(request, context) {
            return super::denied();
        }
        Self::response_for_path(request, done_chan, context, url.path())
    }
}

fn allows_asset(owner: Option<&str>, target: &str, destination: Destination) -> bool {
    matches!(
        (owner, target, destination),
        (
            Some("servo:config"),
            "resource:///config.css",
            Destination::Style
        ) | (
            Some("servo:newtab"),
            "resource:///newtab.css",
            Destination::Style
        ) | (
            Some("servo:newtab"),
            "resource:///servo-color-positive-no-container.svg" |
                "resource:///servo-color-negative-no-container.svg",
            Destination::Image
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_assets_have_one_document_and_destination() {
        let assets = [
            ("servo:config", "resource:///config.css", Destination::Style),
            ("servo:newtab", "resource:///newtab.css", Destination::Style),
            (
                "servo:newtab",
                "resource:///servo-color-positive-no-container.svg",
                Destination::Image,
            ),
            (
                "servo:newtab",
                "resource:///servo-color-negative-no-container.svg",
                Destination::Image,
            ),
        ];
        for (owner, asset, destination) in assets {
            assert!(allows_asset(Some(owner), asset, destination));
            for other in [
                None,
                Some("https://example.test/"),
                Some("servo:preferences"),
            ] {
                assert!(!allows_asset(other, asset, destination));
            }
            assert!(!allows_asset(Some(owner), asset, Destination::None));
            assert!(!allows_asset(
                Some(owner),
                "resource:///preferences.html",
                destination
            ));
        }
        assert!(!allows_asset(
            Some("servo:newtab"),
            "resource:///config.css",
            Destination::Style
        ));
        assert!(!allows_asset(
            Some("servo:config"),
            "resource:///newtab.css",
            Destination::Style
        ));
    }
}
