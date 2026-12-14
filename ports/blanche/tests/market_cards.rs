/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Exercise request rules and publisher disclosures in a mixed marketplace feed.
#[path = "../../../.build/secro/components/servo/tests/common/mod.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use embedder_traits::WebResourceResponse;
use http::{HeaderValue, StatusCode, header};
use servo::{Opts, WebResourceLoad, WebView, WebViewBuilder, WebViewDelegate};

use crate::common::ServoTest;

#[test]
fn scoped_image_rule_preserves_mixed_first_party_feed() {
    struct Cards {
        result: RefCell<Option<String>>,
        images: Cell<usize>,
        feeds: Cell<usize>,
    }
    impl WebViewDelegate for Cards {
        fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
            let url = load.request().url.clone().into_url();
            let (mime, body) = match (url.host_str(), url.path()) {
                (Some("unseen.test" | "allowed.test"), "/disclosures") => {
                    ("text/html; charset=utf-8", "<!doctype html><main></main>")
                },
                (Some("market.test" | "editorial.test" | "publisher.test"), "/page") => {
                    ("text/html", include_str!("fixtures/market_cards.html"))
                },
                (Some("market.test" | "editorial.test" | "publisher.test"), "/api/cards") => {
                    self.feeds.set(self.feeds.get() + 1);
                    (
                        "application/json",
                        r#"[{"kind":"paid","classes":"ads-top__fixed ads-top__fixed-after-rates","title":"Trainers","disclosure":"Paid placement"},{"kind":"product","classes":"ads-top__fixed","title":"Trainers"},{"kind":"promo","classes":"ads-top__fixed-after-rates","title":"Store sale","disclosure":"Store offer"},{"kind":"editorial","classes":"","title":"How advertising works"}]"#,
                    )
                },
                (Some("ads.unknown.test"), "/banner.jpg") => {
                    self.images.set(self.images.get() + 1);
                    (
                        "image/svg+xml",
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2"/></svg>"#,
                    )
                },
                _ => {
                    load.intercept(
                        WebResourceResponse::new(url).status_code(StatusCode::NOT_FOUND),
                    )
                    .finish();
                    return;
                },
            };
            let mut response = WebResourceResponse::new(url);
            response
                .headers
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            response
                .headers
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            let mut stream = load.intercept(response);
            stream.send_body_data(body.as_bytes().to_vec());
            stream.finish();
        }
        fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
            if let Some(title) = title.filter(|s| s.contains(',')) {
                *self.result.borrow_mut() = Some(title);
            }
        }
    }
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        concat!(
            include_str!("fixtures/rules.txt"),
            "\n||ads.unknown.test/banner.jpg|$image,third-party,domain=market.test\n",
            "@@||allowed.test/disclosures$document\n"
        ),
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|builder| {
        builder.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let fixture = Rc::new(Cards {
        result: Default::default(),
        images: Cell::new(0),
        feeds: Cell::new(0),
    });
    let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .url("https://market.test/page?kind=paid".parse().unwrap())
        .delegate(fixture.clone())
        .build();
    for (index, (host, kind, expected, blocked)) in [
        (
            "market.test",
            "paid",
            "Trainers,Paid placement,blocked,hidden",
            true,
        ),
        (
            "market.test",
            "product",
            "Trainers,none,blocked,visible",
            true,
        ),
        (
            "market.test",
            "promo",
            "Store sale,Store offer,blocked,visible",
            true,
        ),
        (
            "editorial.test",
            "editorial",
            "How advertising works,none,loaded,visible",
            false,
        ),
        ("publisher.test", "paid", "Trainers,Paid placement,loaded,hidden", false),
        ("publisher.test", "product", "Trainers,none,loaded,visible", false),
        (
            "publisher.test",
            "promo",
            "Store sale,Store offer,loaded,visible",
            false,
        ),
        (
            "publisher.test",
            "editorial",
            "How advertising works,none,loaded,visible",
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let images_before = fixture.images.get();
        let feeds_before = fixture.feeds.get();
        if index != 0 {
            view.load(format!("https://{host}/page?kind={kind}").parse().unwrap());
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        servo.spin(|| fixture.result.borrow().is_none() && Instant::now() < deadline);
        assert_eq!(fixture.result.take().as_deref(), Some(expected), "{kind}");
        assert_eq!(fixture.images.get() == images_before, blocked);
        assert!(
            fixture.feeds.get() > feeds_before,
            "first-party feed must load"
        );
    }
    for (host, expected) in [("unseen.test", true), ("allowed.test", false)] {
        let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .delegate(fixture.clone())
            .url(format!("https://{host}/disclosures").parse().unwrap())
            .build();
        let deadline = Instant::now() + Duration::from_secs(20);
        servo.spin(|| {
            view.load_status() != servo::LoadStatus::Complete && Instant::now() < deadline
        });
        assert_eq!(view.load_status(), servo::LoadStatus::Complete, "{host}");
        let script = include_str!("fixtures/market_disclosures.js");
        assert_eq!(
            common::evaluate_javascript(&servo, view, format!("({script})({expected})")),
            Ok(servo::JSValue::Boolean(true)),
            "{host}"
        );
    }
}

/// Render synthetic publisher and store blocks through the browser.
#[test]
fn mobile_blocks_report_visible_elements_by_category() {
    use std::collections::BTreeMap;
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/mobile_blocks.json")).unwrap();
    let mut by_host = BTreeMap::<String, Vec<&serde_json::Value>>::new();
    let mut unavailable = BTreeMap::<String, usize>::new();
    for row in &rows {
        if row["dom"].is_object() {
            by_host
                .entry(row["host"].as_str().unwrap().to_owned())
                .or_default()
                .push(row);
        } else {
            *unavailable
                .entry(row["category"].as_str().unwrap().to_owned())
                .or_default() += 1;
        }
    }
    struct Replay(RefCell<String>);
    impl WebViewDelegate for Replay {
        fn notify_new_frame_ready(&self, view: WebView) {
            view.paint();
        }
        fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
            let url = load.request().url.clone().into_url();
            if url.path() != "/sample" {
                load.intercept(WebResourceResponse::new(url).status_code(StatusCode::NOT_FOUND))
                    .finish();
                return;
            }
            let mut response = WebResourceResponse::new(url);
            response.headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            let mut stream = load.intercept(response);
            stream.send_body_data(self.0.borrow().as_bytes().to_vec());
            stream.finish();
        }
    }
    let fixture = Rc::new(Replay(Default::default()));
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        include_bytes!("fixtures/rules.txt"),
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|b| {
        b.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let mut counts = BTreeMap::<String, (usize, usize)>::new();
    for (host, records) in by_host {
        let descriptors: Vec<_> = records.iter().map(|r| &r["dom"]).collect();
        let data = serde_json::to_string(&descriptors)
            .unwrap()
            .replace('<', "\\u003c");
        fixture.0.replace(format!(r#"<!doctype html><body><script>
            for(const [i,d] of {data}.entries()) {{
                const el=document.createElement(d.tag);
                el.className=d.classes;el.textContent=d.text;
                if(d.role)el.setAttribute('role',d.role);
                if(d.label)el.setAttribute('aria-label',d.label);
                el.style.cssText='position:absolute;left:10px;width:300px;height:28px;margin:0;border:0;background:rgb(32,96,144);overflow:hidden;top:'+(10+i*34)+'px';
                document.body.append(el);
            }}
            document.title='ready';
            </script>"#));
        let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .delegate(fixture.clone())
            .url(format!("https://{host}/sample").parse().unwrap())
            .build();
        view.show();
        let until = Instant::now() + Duration::from_secs(20);
        servo.spin(|| view.load_status() != servo::LoadStatus::Complete && Instant::now() < until);
        assert_eq!(
            common::evaluate_javascript(&servo, view.clone(), "document.title"),
            Ok(servo::JSValue::String("ready".into()))
        );
        let capture = Rc::new(RefCell::new(None));
        let target = capture.clone();
        view.take_screenshot(None, move |r| {
            target.replace(Some(r.unwrap()));
        });
        let until = Instant::now() + Duration::from_secs(10);
        servo.spin(|| capture.borrow().is_none() && Instant::now() < until);
        let image = capture.take().expect("missing sample screenshot");
        for (i, r) in records.iter().enumerate() {
            let y = 10 + i as u32 * 34 + 24;
            let visible = (20..290)
                .filter(|x| image.get_pixel(*x, y).0 == [32, 96, 144, 255])
                .count() >
                135;
            let count = counts
                .entry(r["category"].as_str().unwrap().to_owned())
                .or_default();
            if visible {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
            if r["policy"] == "remove" {
                assert!(
                    !visible,
                    "visible unwanted block on {host}: {}",
                    r["category"]
                );
            }
            if r["policy"] == "keep" {
                assert!(visible, "{} {}", host, r["category"]);
            }
        }
    }
    let evaluated: usize = counts.values().map(|(a, b)| a + b).sum();
    assert_eq!(evaluated + unavailable.values().sum::<usize>(), rows.len());
    eprintln!("Synthetic DOM (visible, hidden): {counts:?}; screenshot only: {unavailable:?}");
}

#[test]
fn locked_store_invitation_preserves_the_real_dismissal_control() {
    struct Store;
    impl WebViewDelegate for Store {
        fn notify_new_frame_ready(&self, view: WebView) {
            view.paint();
        }
        fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
            let url = load.request().url.clone().into_url();
            let page = if url.host_str() == Some("shop.search.test") {
                include_bytes!("fixtures/shop_invite.html").as_slice()
            } else {
                include_bytes!("fixtures/grocer_invite.html").as_slice()
            };
            let mut response = WebResourceResponse::new(url);
            response.headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            let mut stream = load.intercept(response);
            stream.send_body_data(page.to_vec());
            stream.finish();
        }
    }
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        include_bytes!("fixtures/rules.txt"),
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|b| {
        b.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .delegate(Rc::new(Store))
        .url("https://grocer.test/offers/".parse().unwrap())
        .build();
    view.show();
    let until = Instant::now() + Duration::from_secs(20);
    servo.spin(|| view.page_title().as_deref() != Some("ready") && Instant::now() < until);
    assert_eq!(
        common::evaluate_javascript(
            &servo,
            view.clone(),
            r#"
        ['image','copy','install','stay','offer'].map(id=>Number(document.getElementById(id).getClientRects().length>0)).join(',')+';'+getComputedStyle(document.body).overflowY
    "#
        ),
        Ok(servo::JSValue::String("0,0,0,1,1;hidden".into()))
    );
    // Wait for a composited frame before native input hit testing.
    let painted = Rc::new(Cell::new(false));
    let done = painted.clone();
    view.take_screenshot(None, move |r| done.set(r.is_ok()));
    let until = Instant::now() + Duration::from_secs(10);
    servo.spin(|| !painted.get() && Instant::now() < until);
    assert!(painted.get());
    common::click_at_point(
        &view,
        webrender_api::units::DevicePoint::new(70., 100.),
        servo::MouseButton::Primary,
    );
    let until = Instant::now() + Duration::from_secs(10);
    servo.spin(|| view.page_title().as_deref() != Some("stayed") && Instant::now() < until);
    assert_eq!(view.page_title().as_deref(), Some("stayed"));
    assert_eq!(
        common::evaluate_javascript(
            &servo,
            view,
            "scrollTo(0,220); scrollY>0 && !document.querySelector('#invite')"
        ),
        Ok(servo::JSValue::Boolean(true))
    );

    let shop = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .delegate(Rc::new(Store))
        .url("https://shop.search.test/".parse().unwrap())
        .build();
    shop.show();
    let until = Instant::now() + Duration::from_secs(20);
    servo.spin(|| shop.page_title().as_deref() != Some("ready") && Instant::now() < until);
    assert_eq!(
        common::evaluate_javascript(
            &servo,
            shop,
            r#"
        ['install','stay','help','product','promo'].map(id=>Number(document.getElementById(id).getClientRects().length>0)).join(',')
    "#
        ),
        Ok(servo::JSValue::String("0,1,1,1,1".into()))
    );
}
