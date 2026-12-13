use std::path::Path;

use percent_encoding::percent_decode_str;
use serde_json::json;

use crate::cdp::check_navigate_result;
use crate::color::{SrgbColor, contrast_ratio, oklch, parse_css_color, parse_css_color_alpha};
use crate::harness::path_to_file_url;

fn must_some<T>(opt: Option<T>, context: &str) -> T {
    match opt {
        Some(value) => value,
        None => panic!("expected Some for {context}"),
    }
}

fn must_ok<T, E: std::fmt::Display>(res: Result<T, E>, context: &str) -> T {
    match res {
        Ok(value) => value,
        Err(err) => panic!("{context}: {err}"),
    }
}

#[test]
fn path_to_file_url_matches_node_oracle_table() {
    let cases = [
        ("/tmp/plain.html", "file:///tmp/plain.html"),
        ("/tmp/a b.html", "file:///tmp/a%20b.html"),
        ("/tmp/a#b.html", "file:///tmp/a%23b.html"),
        ("/tmp/a?b.html", "file:///tmp/a%3Fb.html"),
        ("/tmp/a%20b.html", "file:///tmp/a%2520b.html"),
        ("/tmp/a'b.html", "file:///tmp/a'b.html"),
        ("/tmp/a\"b.html", "file:///tmp/a%22b.html"),
        ("/tmp/a[1].html", "file:///tmp/a%5B1%5D.html"),
        ("/tmp/café.html", "file:///tmp/caf%C3%A9.html"),
        ("/tmp/a%b#c?d e.png", "file:///tmp/a%25b%23c%3Fd%20e.png"),
        ("/", "file:///"),
    ];
    for (raw_path, expected) in cases {
        let actual = path_to_file_url(Path::new(raw_path));
        assert_eq!(actual, expected, "path_to_file_url({raw_path:?}) mismatch");
    }
}

#[test]
fn property_path_to_file_url_round_trips_special_characters() {
    let segments = [
        "dir one",
        "part#frag",
        "part?query=1&b=2",
        "pct%20%23%3F",
        "quotes'and\"both",
        "brackets[0]{1}^`|~",
        "café_日本語",
    ];
    for first in segments {
        for second in segments {
            let joined = format!("/tmp/{first}/{second}.html");
            let url = path_to_file_url(Path::new(&joined));
            assert!(
                url.starts_with("file:///"),
                "file URL must start with file:/// for {joined:?}: {url}"
            );
            let encoded_path = must_some(url.strip_prefix("file://"), "file:// prefix");
            assert!(
                !encoded_path.contains('#') && !encoded_path.contains('?'),
                "encoded path must not contain raw # or ? for {joined:?}: {url}"
            );
            let decoded = must_ok(
                percent_decode_str(encoded_path).decode_utf8(),
                "decoded utf8 path",
            );
            assert_eq!(
                decoded.as_ref(),
                joined,
                "percent-decoding must round-trip exact path"
            );
        }
    }
}

#[test]
fn check_navigate_result_boundary_table() {
    assert!(
        check_navigate_result("file:///tmp/ok.html", &json!({ "frameId": "1" })).is_ok(),
        "absent errorText must succeed"
    );
    assert!(
        check_navigate_result(
            "file:///tmp/ok.html",
            &json!({ "frameId": "1", "errorText": "" })
        )
        .is_ok(),
        "empty errorText must succeed"
    );
    let not_found = check_navigate_result(
        "file:///tmp/missing.html",
        &json!({ "frameId": "1", "errorText": "net::ERR_FILE_NOT_FOUND" }),
    );
    assert!(
        not_found
            .as_ref()
            .is_err_and(|err| err.to_string().contains("net::ERR_FILE_NOT_FOUND")),
        "ERR_FILE_NOT_FOUND must fail with errorText: {not_found:?}"
    );
    let refused = check_navigate_result(
        "http://127.0.0.1:1/",
        &json!({ "frameId": "1", "errorText": "net::ERR_CONNECTION_REFUSED" }),
    );
    assert!(
        refused
            .as_ref()
            .is_err_and(|err| err.to_string().contains("net::ERR_CONNECTION_REFUSED")),
        "ERR_CONNECTION_REFUSED must fail with errorText: {refused:?}"
    );
}

#[test]
fn css_color4_oklch_and_oklab_culori_oracle_table() {
    let white = SrgbColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    let cases = [
        ("oklch(0.7 0.15 180)", 0.0, 0.735_337, 0.634_997, 2.4214),
        ("oklch(70% 0.15 180deg)", 0.0, 0.735_337, 0.634_997, 2.4214),
        ("oklch(0.7 0.15 0.5turn)", 0.0, 0.735_337, 0.634_997, 2.4214),
        (
            "oklch(0.7 0.15 3.14159265rad)",
            0.0,
            0.735_337,
            0.634_997,
            2.4214,
        ),
        ("oklch(0.7 0.15 200grad)", 0.0, 0.735_337, 0.634_997, 2.4214),
        (
            "oklch(0.872 0.01 258.338)",
            0.819_018,
            0.835_815,
            0.861_009,
            1.472,
        ),
        (
            "oklch(0.623 0.214 259.815)",
            0.169_333,
            0.498_049,
            1.0,
            3.7612,
        ),
        (
            "oklch(0.2 0.05 260)",
            0.030_568,
            0.083_993,
            0.173_903,
            18.1454,
        ),
        (
            "oklab(0.6 -0.1 0.1)",
            0.348_346,
            0.572_928,
            0.198_555,
            3.7582,
        ),
        (
            "oklab(60% -25% 25%)",
            0.348_346,
            0.572_928,
            0.198_555,
            3.7582,
        ),
    ];
    for (input, er, eg, eb, expected_cr) in cases {
        let rgb = must_some(parse_css_color(input), input);
        assert!(
            (rgb.r - er).abs() < 0.002 && (rgb.g - eg).abs() < 0.002 && (rgb.b - eb).abs() < 0.002,
            "sRGB mismatch for {input}: got {rgb:?}, expected ({er}, {eg}, {eb})"
        );
        let cr = contrast_ratio(rgb, white);
        assert!(
            (cr - expected_cr).abs() < 0.02,
            "contrast mismatch for {input}: got {cr:.4}, expected {expected_cr:.4}"
        );
    }
}

#[test]
fn css_color4_color_fn_and_lab_culori_oracle_table() {
    let white = SrgbColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    let cases = [
        ("color(srgb 0.8 0.8 0.8)", 0.8, 0.8, 0.8, 1.6059),
        ("color(srgb 0.2 0.4 0.8 / 0.9)", 0.2, 0.4, 0.8, 5.3664),
        (
            "color(srgb-linear 0.5 0.5 0.5)",
            0.735_357,
            0.735_357,
            0.735_357,
            1.9091,
        ),
        ("color(display-p3 0.9 0.9 0.9)", 0.9, 0.9, 0.9, 1.2539),
        (
            "color(display-p3 0.2 0.3 0.7)",
            0.168_316,
            0.303_386,
            0.725_795,
            7.3035,
        ),
        (
            "color(a98-rgb 0.5 0.5 0.5)",
            0.503_993,
            0.503_993,
            0.503_993,
            3.9215,
        ),
        (
            "color(rec2020 0.5 0.5 0.5)",
            0.546_584,
            0.546_584,
            0.546_584,
            3.3902,
        ),
        (
            "color(xyz-d65 0.2 0.3 0.4)",
            0.0,
            0.654_239,
            0.644_299,
            2.9773,
        ),
        (
            "color(xyz-d50 0.2 0.3 0.4)",
            0.0,
            0.659_523,
            0.740_505,
            2.8581,
        ),
        ("lab(80 10 -10)", 0.826_588, 0.754_839, 0.852_249, 1.7003),
        ("lch(80 20 120)", 0.742_139, 0.797_889, 0.648_818, 1.7069),
        ("hsl(0.5turn 50% 40% / 0.5)", 0.2, 0.6, 0.6, 3.4106),
    ];
    for (input, er, eg, eb, expected_cr) in cases {
        let (rgb, _) = must_some(parse_css_color_alpha(input), input);
        assert!(
            (rgb.r - er).abs() < 0.003 && (rgb.g - eg).abs() < 0.003 && (rgb.b - eb).abs() < 0.003,
            "sRGB mismatch for {input}: got {rgb:?}, expected ({er}, {eg}, {eb})"
        );
        let cr = contrast_ratio(rgb, white);
        assert!(
            (cr - expected_cr).abs() < 0.03,
            "contrast mismatch for {input}: got {cr:.4}, expected {expected_cr:.4}"
        );
    }
    let (_, alpha) = must_some(
        parse_css_color_alpha("oklch(0.7 0.15 180 / 50%)"),
        "oklch alpha",
    );
    assert!((alpha - 0.5).abs() < 1e-6, "oklch alpha mismatch: {alpha}");
}

#[test]
fn property_oklch_and_rgb_forms_match_contrast_verdict() {
    let white = SrgbColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    let steps = [0_u8, 32, 64, 96, 128, 160, 192, 224, 255];
    for r in steps {
        for g in steps {
            for b in steps {
                let rgb_str = format!("rgb({r}, {g}, {b})");
                let rgb = must_some(parse_css_color(&rgb_str), &rgb_str);
                let (l, c, h) = oklch(rgb);
                let oklch_str = format!("oklch({l:.6} {c:.6} {h:.6})");
                let parsed = must_some(parse_css_color(&oklch_str), &oklch_str);
                let cr_rgb = contrast_ratio(rgb, white);
                let cr_oklch = contrast_ratio(parsed, white);
                assert!(
                    (cr_rgb - cr_oklch).abs() < 0.01,
                    "contrast drift for {rgb_str} vs {oklch_str}: {cr_rgb:.4} vs {cr_oklch:.4}"
                );
                if (cr_rgb - 4.5).abs() > 0.02 {
                    assert_eq!(
                        cr_rgb >= 4.5,
                        cr_oklch >= 4.5,
                        "WCAG AA verdict mismatch for {rgb_str} vs {oklch_str}"
                    );
                }
            }
        }
    }
}
