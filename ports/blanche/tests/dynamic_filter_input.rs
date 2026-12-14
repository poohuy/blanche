/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#[path = "../../../.build/secro/components/servo/tests/common/mod.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use embedder_traits::WebResourceResponse;
use http::{HeaderValue, StatusCode, header};
use servo::{
    InputEvent, JSValue, MouseButton, Opts, TouchEvent, TouchEventType, TouchId, TouchPointerType,
    WebResourceLoad, WebView, WebViewBuilder, WebViewDelegate,
};
use webrender_api::units::DevicePoint;

use crate::common::{ServoTest, click_at_point, evaluate_javascript};

struct Market {
    ad_loads: Cell<usize>,
}
impl WebViewDelegate for Market {
    fn notify_new_frame_ready(&self, view: WebView) {
        view.paint();
    }
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        if url.host_str() == Some("ad.test") {
            self.ad_loads.set(self.ad_loads.get() + 1);
        }
        if url.as_str() == "https://market.test/nested" {
            let mut response = WebResourceResponse::new(url);
            response
                .headers
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
            let mut stream = load.intercept(response);
            stream.send_body_data(br#"<!doctype html><style>*{margin:0;padding:0}iframe{display:block;width:115px;height:100px;border:0}body{background:white}</style><button id="before">Before</button><iframe tabindex="0" src="https://ad.test/slot"></iframe><button id="after">After</button>"#.to_vec());
            stream.finish();
            return;
        }
        let page = matches!(
            url.as_str(),
            "https://market.test/market" | "https://compact.market.test/market"
        );
        let mut response = WebResourceResponse::new(url);
        if !page {
            load.intercept(response.status_code(StatusCode::NOT_FOUND))
                .finish();
            return;
        }
        response
            .headers
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        let mut stream = load.intercept(response);
        stream.send_body_data(include_bytes!("fixtures/dynamic_market.html").to_vec());
        stream.finish();
    }
}

#[test]
fn blocked_frame_consumes_tap_and_preserves_marketplace_scroll() {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("ad-filters.txt"),
        "||ad.test/slot$subdocument,third-party\n",
    )
    .unwrap();
    let servo = ServoTest::new_with_builder(|b| {
        b.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let market = Rc::new(Market {
        ad_loads: Cell::new(0),
    });
    let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
        .delegate(market.clone())
        .url("https://market.test/market".parse().unwrap())
        .build();
    view.show();
    view.set_focused(true);
    let js = |source: &str| evaluate_javascript(&servo, view.clone(), source).unwrap();
    let pump = |ms| {
        let deadline = Instant::now() + Duration::from_millis(ms);
        servo.spin(|| Instant::now() < deadline);
    };
    let screenshot = || {
        let image = Rc::new(RefCell::new(None));
        let received = image.clone();
        view.take_screenshot(None, move |result| {
            received.replace(Some(result.unwrap()));
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        servo.spin(|| image.borrow().is_none() && Instant::now() < deadline);
        image.take().expect("missing WebView screenshot")
    };
    let has_hatch = |x: u32, y: u32| {
        let image = screenshot();
        let mut levels = std::collections::BTreeSet::new();
        for i in x..x + 12 {
            for j in y..y + 12 {
                let [r, g, b, a] = image.get_pixel(i, j).0;
                if r == g && g == b && (100..180).contains(&r) && a == 255 {
                    levels.insert(r);
                }
            }
        }
        levels.len() >= 2
    };
    let touch = |kind, x: f32, y: f32| {
        view.notify_input_event(InputEvent::Touch(TouchEvent::new(
            kind,
            TouchId(1),
            DevicePoint::new(x, y).into(),
            TouchPointerType::Touch,
        )));
        pump(40);
    };
    let number = |expression: &str| match js(expression) {
        JSValue::Number(value) => value,
        other => panic!("expected a number for {expression}, got {other:?}"),
    };
    let original = number("document.documentElement.scrollHeight");
    assert!(has_hatch(50, 100), "initial mask must be painted");
    touch(TouchEventType::Down, 75., 165.);
    touch(TouchEventType::Up, 75., 165.);
    pump(150);
    assert_eq!(
        js("window.pageDowns+window.cardClicks"),
        JSValue::Number(0.)
    );
    click_at_point(&view, DevicePoint::new(275., 100.), MouseButton::Primary);
    pump(100);
    assert_eq!(js("window.cardClicks"), JSValue::Number(1.));
    let before = js("window.pageDowns");
    touch(TouchEventType::Down, 75., 185.);
    touch(TouchEventType::Move, 75., 150.);
    js("expandFeed()");
    touch(TouchEventType::Move, 75., 100.);
    touch(TouchEventType::Move, 75., 60.);
    touch(TouchEventType::Up, 75., 60.);
    pump(350);
    let scroll = number("scrollY");
    let height = number("document.documentElement.scrollHeight");
    eprintln!("market scroll={scroll:?} height={original:?}->{height:?}");
    assert!(scroll > 0.0);
    assert_eq!(js("window.pageDowns"), before);
    assert_eq!(js("window.cardClicks"), JSValue::Number(1.));
    assert_eq!(height - original, 128.0);
    // A touch fling and a compositor frame can outlive the input ACK.
    // Wait for the end of scrolling before repositioning the viewport.
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut stable_since = Instant::now();
    let mut last = number("scrollY");
    while stable_since.elapsed() < Duration::from_millis(200) {
        assert!(Instant::now() < deadline, "touch scroll did not settle");
        pump(40);
        let position = number("scrollY");
        if position != last {
            stable_since = Instant::now();
            last = position;
        }
    }
    js("scrollTo(0,0)");
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        if number("scrollY") == 0.0 && has_hatch(210, 100) && !has_hatch(50, 100) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "moved mask did not reach the viewport, scrollY={}",
            number("scrollY")
        );
        pump(40);
    }
    js("for (let i=0; i<7; i++) expandFeed(); scrollTo(0,80)");
    pump(250);
    assert_eq!(
        number("document.documentElement.scrollHeight") - original,
        8.0 * 128.0
    );
    assert_eq!(number("scrollY"), 80.0);
    assert!(has_hatch(210, 55));
    touch(TouchEventType::Down, 230., 55.);
    touch(TouchEventType::Move, 230., 80.);
    touch(TouchEventType::Move, 230., 125.);
    touch(TouchEventType::Up, 230., 165.);
    pump(250);
    assert!(number("scrollY") < 80.0);
    assert_eq!(js("window.pageDowns"), before);
    assert_eq!(js("window.cardClicks"), JSValue::Number(1.0));
    // Wrap a real filtered navigation in an ordinary same-origin frame at non-unit zoom.
    js(
        "document.body.innerHTML='<iframe id=outer src=/nested style=position:absolute;top:12px;left:12px;width:220px;height:190px;border:0></iframe>';scrollTo(0,0)",
    );
    view.set_page_zoom(1.5);
    let until = Instant::now() + Duration::from_secs(10);
    while js("!!document.querySelector('#outer')?.contentDocument?.getElementById('after')") !=
        JSValue::Boolean(true) ||
        !has_hatch(60, 95)
    {
        assert!(
            Instant::now() < until,
            "nested filtered region did not paint at the zoomed position"
        );
        pump(40);
    }
    js("document.querySelector('#outer').contentDocument.getElementById('before').focus()");
    for state in [servo::KeyState::Down, servo::KeyState::Up] {
        view.notify_input_event(InputEvent::Keyboard(
            servo::KeyboardEvent::from_state_and_key(
                state,
                servo::Key::Named(servo::NamedKey::Tab),
            ),
        ));
    }
    let until = Instant::now() + Duration::from_secs(6);
    while js("document.querySelector('#outer').contentDocument.activeElement.id") !=
        JSValue::String("after".into())
    {
        assert!(
            Instant::now() < until,
            "Tab must advance to the button after the masked frame"
        );
        pump(40);
    }
    assert_eq!(market.ad_loads.get(), 0);
}

/// A site-specific rule can collapse confirmed slots. The page can measure the effect.
#[test]
fn collapsing_confirmed_slots_preserves_products_and_exposes_the_geometry_change() {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("ad-filters.txt"),
        "||ad.test/slot$subdocument,third-party\ncompact.market.test##div.sponsored-slot.verified-ad\n").unwrap();
    let servo = ServoTest::new_with_builder(|builder| {
        builder.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let market = Rc::new(Market {
        ad_loads: Cell::new(0),
    });
    for (host, delta, box_height) in [("market.test", 1024, 128), ("compact.market.test", 0, 0)] {
        let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .delegate(market.clone())
            .url(format!("https://{host}/market").parse().unwrap())
            .build();
        view.show();
        let until = Instant::now() + Duration::from_secs(20);
        servo.spin(|| view.load_status() != servo::LoadStatus::Complete && Instant::now() < until);
        let result = evaluate_javascript(
            &servo,
            view.clone(),
            r#"(() => {
            const feed = document.querySelector('#feed');
            const initial = document.documentElement.scrollHeight;
            for (let i = 0; i < 8; i++) expandFeed();
            const growth = document.documentElement.scrollHeight - initial;
            const height = feed.firstElementChild.getBoundingClientRect().height;
            const slots = feed.children.length;
            const product = document.createElement('div');
            product.className = 'sponsored-slot';
            product.textContent = 'Store card';
            feed.append(product);
            return [slots, growth, height, product.getBoundingClientRect().height].join(',');
        })()"#,
        )
        .unwrap();
        assert_eq!(
            result,
            JSValue::String(format!("8,{delta},{box_height},128"))
        );
    }
    assert_eq!(market.ad_loads.get(), 0);
}

// Compare the same scrolling workload with one active view and two additional
// background views. Timings describe this software-rendered test environment.
fn sample_market_frames(collapse: bool) {
    let profile = tempfile::tempdir().unwrap();
    let mut rules = "||ad.test/slot$subdocument,third-party\n".to_string();
    if collapse {
        rules.push_str("market.test##div.sponsored-slot.verified-ad\n");
    }
    std::fs::write(profile.path().join("ad-filters.txt"), rules).unwrap();
    let servo = ServoTest::new_with_builder(|b| {
        b.opts(Opts {
            storage_directory: Some(profile.path().into()),
            ..Default::default()
        })
    });
    let market = Rc::new(Market {
        ad_loads: Cell::new(0),
    });
    let mut views: Vec<WebView> = Vec::new();
    for count in 1..=3 {
        let view = WebViewBuilder::new(servo.servo(), servo.rendering_context.clone())
            .delegate(market.clone())
            .url("https://market.test/market".parse().unwrap())
            .build();
        if let Some(previous) = views.last() {
            previous.hide();
        }
        view.show();
        let until = Instant::now() + Duration::from_secs(20);
        servo.spin(|| view.load_status() != servo::LoadStatus::Complete && Instant::now() < until);
        assert_eq!(view.load_status(), servo::LoadStatus::Complete);
        if count != 2 {
            evaluate_javascript(
                &servo,
                view.clone(),
                include_str!("fixtures/market_frame_sample.js"),
            )
            .unwrap();
            let until = Instant::now() + Duration::from_secs(15);
            while view.page_title().is_none_or(|s| !s.starts_with('[')) && Instant::now() < until {
                servo.servo().spin_event_loop();
                view.paint();
                std::thread::sleep(Duration::from_millis(2));
            }
            let report: serde_json::Value =
                serde_json::from_str(&view.page_title().unwrap_or_default())
                    .expect("missing frame sample");
            assert_eq!(report[0], 32);
            assert!(report[1].as_f64().unwrap() > 0.0);
            assert_eq!(report[3], !collapse);
            eprintln!("market frames collapse={collapse} views={count} {report}");
        }
        views.push(view);
    }
    assert_eq!(market.ad_loads.get(), 0);
}

#[test]
fn scrolling_market_with_cosmetic_rules() {
    sample_market_frames(true);
}
#[test]
fn scrolling_market_with_network_rules_only() {
    sample_market_frames(false);
}
