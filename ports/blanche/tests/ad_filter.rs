/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Check the profile filter from page script through Fetch and the embedder.
#[path = "../../../.build/secro/components/servo/tests/common/mod.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use embedder_traits::WebResourceResponse;
use http::{HeaderValue, StatusCode, header};
use servo::{Opts, WebResourceLoad, WebView, WebViewBuilder, WebViewDelegate};

use crate::common::ServoTest;

const PAGE: &str = r#"<!doctype html><body>
<script src="https://search.test/ads/system/header-bidding.js"></script>
<script src="https://content.adnet.test/placement.core.2.js"></script>
<script src="https://assets.test/content.js"></script>
<script>
document.title = [window.bidding, window.placement, window.contentLoaded].map(Boolean).join(",");
</script>"#;

#[derive(Default)]
struct FilterFixture {
    bidding_requests: Cell<usize>,
    placement_requests: Cell<usize>,
    result: RefCell<Option<String>>,
}

impl WebViewDelegate for FilterFixture {
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        let (kind, body) = match (url.host_str(), url.path()) {
            (Some("shop.test"), "/filter-history") => (
                "text/html",
                r#"<!doctype html><body><script>
                async function load() {
                    return new Promise(resolve => {
                        const script = document.createElement("script");
                        script.onload = () => resolve("allowed");
                        script.onerror = () => resolve("blocked");
                        script.src = "https://assets.test/advert.js";
                        document.body.append(script);
                    });
                }
                (async () => {
                    const results = [await load()];
                    history.pushState(null, "", "/checkout");
                    results.push(await load());
                    history.replaceState(null, "", "/private");
                    results.push(await load());
                    document.title = results.join(",");
                })().catch(e => { document.title = "error," + e; });
                </script>"#,
            ),
            (Some("assets.test"), "/advert.js") => ("text/javascript", ""),
            (Some("shop.test" | "second.test"), "/owner") => (
                "text/html",
                r#"<!doctype html><script src="/owner.js"></script>"#,
            ),
            (Some("shop.test" | "second.test"), "/owner.js") => {
                ("text/javascript", include_str!("fixtures/profile_owner.js"))
            },
            (Some("shop.test"), "/owner-host") => ("text/plain", "shop.test"),
            (Some("second.test"), "/owner-host") => ("text/plain", "second.test"),
            (Some("shop.test" | "search.test" | "content.adnet.test"), "/page") => {
                ("text/html", PAGE)
            },
            (Some("search.test"), "/ads/system/header-bidding.js") => {
                self.bidding_requests.set(self.bidding_requests.get() + 1);
                ("text/javascript", "window.bidding = true;")
            },
            (Some("content.adnet.test"), "/placement.core.2.js") => {
                self.placement_requests.set(self.placement_requests.get() + 1);
                ("text/javascript", "window.placement = true;")
            },
            (Some("assets.test"), "/content.js") => {
                ("text/javascript", "window.contentLoaded = true;")
            },
            _ => {
                load.intercept(WebResourceResponse::new(url).status_code(StatusCode::NOT_FOUND))
                    .finish();
                return;
            },
        };
        let mut response = WebResourceResponse::new(url);
        response
            .headers
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        response
            .headers
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        let mut stream = load.intercept(response);
        stream.send_body_data(body.as_bytes().to_vec());
        stream.finish();
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        if let Some(title) = title.filter(|t| t.contains(',')) {
            *self.result.borrow_mut() = Some(title);
        }
    }
}

#[test]
fn shipped_snapshot_blocks_only_third_party_scripts() {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        include_bytes!("fixtures/rules.txt"),
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|builder| {
        builder.opts(Opts {
            storage_directory: Some(profile.path().to_owned()),
            ..Default::default()
        })
    });
    let fixture = Rc::new(FilterFixture::default());
    let webview = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .url("https://shop.test/page".parse().unwrap())
        .delegate(fixture.clone())
        .build();
    let check = |expected: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < deadline);
        assert_eq!(fixture.result.take().as_deref(), Some(expected));
    };
    check("false,false,true");
    let shipped = include_str!("fixtures/rules.txt");
    let rules = shipped
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('!'))
        .count();
    assert_eq!(
        servo.servo().network_manager().local_filter_rule_count(),
        Some(rules)
    );
    assert_eq!(fixture.bidding_requests.get(), 0);
    assert_eq!(fixture.placement_requests.get(), 0);

    webview.load("https://search.test/page".parse().unwrap());
    check("true,false,true");
    let first_party_bidding_requests = fixture.bidding_requests.get();
    assert!(first_party_bidding_requests > 0);
    assert_eq!(fixture.placement_requests.get(), 0);

    webview.load("https://content.adnet.test/page".parse().unwrap());
    check("false,true,true");
    assert_eq!(fixture.bidding_requests.get(), first_party_bidding_requests);
    assert!(fixture.placement_requests.get() > 0);
}

#[test]
fn document_filter_exception_follows_the_committed_history_path() {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        "||assets.test/advert.js|$script\n@@||shop.test/checkout|$document",
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|builder| {
        builder.opts(Opts {
            storage_directory: Some(profile.path().to_owned()),
            ..Default::default()
        })
    });
    let fixture = Rc::new(FilterFixture::default());
    let _view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .url("https://shop.test/filter-history".parse().unwrap())
        .delegate(fixture.clone())
        .build();
    let deadline = Instant::now() + Duration::from_secs(30);
    servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < deadline);
    assert_eq!(
        fixture.result.take().as_deref(),
        Some("blocked,allowed,blocked")
    );
}

/// Each launch creates a fresh engine, as it would after restarting a desktop profile.
#[test]
#[ignore = "requires AD_FILTER_RULES_BIN pointing to the built local installer"]
fn local_installer_profiles_across_restarts() {
    use std::process::Command;

    const PROFILE: &str = "BLANCHE_TEST_PROFILE";
    if let Some(profile) = std::env::var_os(PROFILE) {
        let servo = ServoTest::new_with_builder(|builder| {
            builder
                .preferences(servo::Preferences {
                    dom_indexeddb_enabled: true,
                    network_http_proxy_uri: String::new(),
                    network_https_proxy_uri: String::new(),
                    ..Default::default()
                })
                .opts(Opts {
                    storage_directory: Some(std::path::PathBuf::from(&profile)),
                    ..Default::default()
                })
        });
        let fixture = Rc::new(FilterFixture::default());
        let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .url("https://shop.test/page".parse().unwrap())
            .delegate(fixture.clone())
            .build();
        let deadline = Instant::now() + Duration::from_secs(30);
        servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < deadline);
        let expected = std::env::var("BLANCHE_TEST_BIDDING").unwrap() == "yes";
        assert_eq!(
            fixture.result.take(),
            Some(format!("{expected},false,true"))
        );
        assert_eq!(fixture.bidding_requests.get() > 0, expected);
        assert_eq!(fixture.placement_requests.get(), 0);
        let label = std::env::var("BLANCHE_TEST_MARKER").unwrap();
        assert!(matches!(label.as_str(), "A" | "B"));
        let first = std::env::var("BLANCHE_TEST_FIRST").unwrap() == "yes";
        let previous = crate::common::evaluate_javascript(
            &servo,
            view.clone(),
            format!(
                "const old = localStorage.getItem('marker'); localStorage.setItem('marker', '{label}'); String(old)"
            ),
        );
        assert_eq!(
            previous,
            Ok(servo::JSValue::String(if first {
                "null".into()
            } else {
                label.clone()
            }))
        );
        let visit_owner = |view: &WebView, host: &str, marker: &str, old: &str| {
            view.load(
                format!("https://{host}/owner?marker={marker}")
                    .parse()
                    .unwrap(),
            );
            let until = Instant::now() + Duration::from_secs(25);
            servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < until);
            assert_eq!(
                fixture.result.take(),
                Some(format!("owner,{old},{marker},{host}"))
            );
        };
        visit_owner(
            &view,
            "shop.test",
            &label,
            if first { "empty" } else { &label },
        );
        let second = format!("{label}-second");
        visit_owner(
            &view,
            "second.test",
            &second,
            if first { "empty" } else { &second },
        );
        drop(view);
        let reopened = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .delegate(fixture.clone())
            .url(
                format!("https://shop.test/owner?marker={label}")
                    .parse()
                    .unwrap(),
            )
            .build();
        let until = Instant::now() + Duration::from_secs(25);
        servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < until);
        assert_eq!(
            fixture.result.take(),
            Some(format!("owner,{label},{label},shop.test"))
        );
        if let Some(change) = std::env::var_os("BLANCHE_TEST_RULE_CHANGE") {
            let mut installer = Command::new(std::env::var_os("AD_FILTER_RULES_BIN").unwrap());
            if change == "rollback" {
                installer.arg("rollback").arg(&profile);
            } else {
                installer.arg("install").arg(&profile).arg(change);
            }
            assert!(installer.status().unwrap().success());
            // The running network component keeps its original snapshot until restart.
            reopened.load("https://shop.test/page?after-update".parse().unwrap());
            let until = Instant::now() + Duration::from_secs(25);
            servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < until);
            assert_eq!(
                fixture.result.take(),
                Some(format!("{expected},false,true"))
            );
        }
        return;
    }

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let shipped = root.join("baseline.txt");
    let exception = root.join("exception.txt");
    let rules = include_str!("fixtures/rules.txt");
    std::fs::write(&shipped, rules).unwrap();
    std::fs::write(
        &exception,
        format!("{rules}\n@@||search.test/ads/system/header-bidding.js$script,domain=shop.test\n"),
    )
    .unwrap();
    let binary = std::env::var_os("AD_FILTER_RULES_BIN").expect("set AD_FILTER_RULES_BIN");
    for name in ["A", "B"] {
        let profile = root.join(name);
        std::fs::create_dir(&profile).unwrap();
        assert!(
            Command::new(&binary)
                .arg("install")
                .arg(profile)
                .arg(&shipped)
                .status()
                .unwrap()
                .success()
        );
    }
    let visit = |name: &str, allowed: bool, first: bool, change: Option<&std::ffi::OsStr>| {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.env_remove("BLANCHE_TEST_RULE_CHANGE");
        if let Some(action) = change {
            child.env("BLANCHE_TEST_RULE_CHANGE", action);
        }
        let status = child
            .args([
                "--ignored",
                "--exact",
                "local_installer_profiles_across_restarts",
            ])
            .env(PROFILE, root.join(name))
            .env("BLANCHE_TEST_BIDDING", if allowed { "yes" } else { "no" })
            .env("BLANCHE_TEST_MARKER", name)
            .env("BLANCHE_TEST_FIRST", if first { "yes" } else { "no" })
            .status()
            .unwrap();
        assert!(
            status.success(),
            "profile {name}, allowed {allowed}, first visit {first}"
        );
    };
    visit("B", false, true, None);
    visit("A", false, true, Some(exception.as_os_str()));
    visit("B", false, false, None);
    visit("A", true, false, Some(std::ffi::OsStr::new("rollback")));
    visit("A", false, false, None);
    visit("B", false, false, None);
}
