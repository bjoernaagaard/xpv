use super::path_to_file_url;
use percent_encoding::percent_decode_str;
use std::path::Path;

#[test]
fn path_to_file_url_matches_node_oracle_table() {
    let cases = [
        (
            r"C:\Users\a b\chart.html",
            "file:///C:/Users/a%20b/chart.html",
        ),
        ("charts/a b.html", "file:///charts/a%20b.html"),
        ("", "file:///"),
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
            let encoded_path = url.strip_prefix("file://").expect("file:// prefix");
            assert!(
                !encoded_path.contains('#') && !encoded_path.contains('?'),
                "encoded path must not contain raw # or ? for {joined:?}: {url}"
            );
            let decoded = percent_decode_str(encoded_path)
                .decode_utf8()
                .expect("decoded utf8 path");
            assert_eq!(
                decoded.as_ref(),
                joined,
                "percent-decoding must round-trip exact path"
            );
        }
    }
}

#[test]
fn preview_html_escaping_boundaries() {
    for (raw, expected) in [
        ("", ""),
        ("café 日本", "café 日本"),
        ("&amp;", "&amp;amp;"),
        ("<&>\"'", "&lt;&amp;&gt;&quot;&#39;"),
    ] {
        assert_eq!(super::escape_html(raw), expected, "{raw:?}");
    }
}

#[test]
fn fragment_wrapper_boundaries() {
    for (html, fragment) in [
        ("", true),
        ("<svg></svg>", true),
        ("<table></table>", true),
        (" <!DOCTYPE html><p>ok", false),
        ("<HTML lang='es'></HTML>", false),
    ] {
        let page = super::wrap_if_fragment(html);
        if fragment {
            assert!(
                page.contains("<body") && page.contains(&format!(">{html}</body>")),
                "fragment {html:?}: {page}"
            );
        } else {
            assert_eq!(page, html, "complete document {html:?}");
        }
    }
}
