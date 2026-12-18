use super::{SrgbColor, contrast_ratio, oklch, parse_css_color, parse_css_color_alpha};

#[test]
fn css_color4_oklch_and_oklab_culori_oracle_table() {
    let white = SrgbColor::WHITE;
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
        let rgb = parse_css_color(input).expect(input);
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

const COLOR4_CASES: &[(&str, [f64; 3], f64, f64)] = &[
    ("color(srgb 0.8 0.8 0.8)", [0.8, 0.8, 0.8], 1.6059, 1.0),
    (
        "color(srgb 0.2 0.4 0.8 / 0.9)",
        [0.2, 0.4, 0.8],
        5.3664,
        0.9,
    ),
    (
        "color(srgb-linear 0.5 0.5 0.5)",
        [0.735_357, 0.735_357, 0.735_357],
        1.9091,
        1.0,
    ),
    (
        "color(display-p3 0.9 0.9 0.9)",
        [0.9, 0.9, 0.9],
        1.2539,
        1.0,
    ),
    (
        "color(display-p3 0.2 0.3 0.7)",
        [0.168_316, 0.303_386, 0.725_795],
        7.3035,
        1.0,
    ),
    (
        "color(a98-rgb 0.5 0.5 0.5)",
        [0.503_993, 0.503_993, 0.503_993],
        3.9215,
        1.0,
    ),
    (
        "color(rec2020 0.5 0.5 0.5)",
        [0.546_584, 0.546_584, 0.546_584],
        3.3902,
        1.0,
    ),
    (
        "color(xyz-d65 0.2 0.3 0.4)",
        [0.0, 0.654_239, 0.644_299],
        2.9773,
        1.0,
    ),
    (
        "color(xyz-d50 0.2 0.3 0.4)",
        [0.0, 0.659_523, 0.740_505],
        2.8581,
        1.0,
    ),
    (
        "lab(80 10 -10)",
        [0.826_588, 0.754_839, 0.852_249],
        1.7003,
        1.0,
    ),
    (
        "lch(80 20 120)",
        [0.742_139, 0.797_889, 0.648_818],
        1.7069,
        1.0,
    ),
    ("hsl(0.5turn 50% 40% / 0.5)", [0.2, 0.6, 0.6], 3.4106, 0.5),
];

#[test]
fn css_color4_color_fn_and_lab_culori_oracle_table() {
    for &(input, [er, eg, eb], expected_cr, expected_alpha) in COLOR4_CASES {
        let (rgb, alpha) = parse_css_color_alpha(input).expect(input);
        assert!(
            (alpha - expected_alpha).abs() < 1e-6,
            "{input}: alpha {alpha}, expected {expected_alpha}"
        );
        assert!(
            (rgb.r - er).abs() < 0.003 && (rgb.g - eg).abs() < 0.003 && (rgb.b - eb).abs() < 0.003,
            "sRGB mismatch for {input}: got {rgb:?}, expected ({er}, {eg}, {eb})"
        );
        let cr = contrast_ratio(rgb, SrgbColor::WHITE);
        assert!(
            (cr - expected_cr).abs() < 0.03,
            "contrast mismatch for {input}: got {cr:.4}, expected {expected_cr:.4}"
        );
    }
    let (_, alpha) = parse_css_color_alpha("oklch(0.7 0.15 180 / 50%)").expect("oklch alpha");
    assert!((alpha - 0.5).abs() < 1e-6, "oklch alpha mismatch: {alpha}");
}

#[test]
fn property_oklch_and_rgb_preserve_contrast_ratio() {
    let white = SrgbColor::WHITE;
    let steps = [0_u8, 32, 64, 96, 128, 160, 192, 224, 255];
    for r in steps {
        for g in steps {
            for b in steps {
                let rgb_str = format!("rgb({r}, {g}, {b})");
                let rgb = parse_css_color(&rgb_str).expect(&rgb_str);
                let (l, c, h) = oklch(rgb);
                let oklch_str = format!("oklch({l:.6} {c:.6} {h:.6})");
                let parsed = parse_css_color(&oklch_str).expect(&oklch_str);
                let cr_rgb = contrast_ratio(rgb, white);
                let cr_oklch = contrast_ratio(parsed, white);
                assert!(
                    (cr_rgb - cr_oklch).abs() < 0.01,
                    "contrast drift for {rgb_str} vs {oklch_str}: {cr_rgb:.4} vs {cr_oklch:.4}"
                );
            }
        }
    }
}

#[test]
fn css_channel_and_alpha_boundaries() {
    for (input, expected) in [
        ("#f30", [1.0, 0.2, 0.0, 1.0]),
        ("#f306", [1.0, 0.2, 0.0, 0.4]),
        ("#FF3300", [1.0, 0.2, 0.0, 1.0]),
        ("#FF330080", [1.0, 0.2, 0.0, 128.0 / 255.0]),
        ("rgb(100% 20% 0% / 25%)", [1.0, 0.2, 0.0, 0.25]),
        ("rgba(255,51,0,0.4)", [1.0, 0.2, 0.0, 0.4]),
        ("hsl(120 100% 50%)", [0.0, 1.0, 0.0, 1.0]),
        ("hsla(240,100%,50%,25%)", [0.0, 0.0, 1.0, 0.25]),
        ("hsl(none none 50% / none)", [0.5, 0.5, 0.5, 0.0]),
        ("transparent", [0.0; 4]),
    ] {
        let (rgb, alpha) = parse_css_color_alpha(input).expect(input);
        let got = [rgb.r, rgb.g, rgb.b, alpha];
        assert!(
            got.into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-9),
            "{input}: {got:?}, expected {expected:?}"
        );
    }
}

#[test]
fn malformed_css_colors_are_rejected() {
    for input in [
        "#12",
        "#12345",
        "#1234567",
        "#123456789",
        "#ggg",
        "#+f+f+f",
        "#ffffff+1",
        "rgb(255 0 / 50%)",
        "rgb(255 0 0 1)",
        "rgba(0,0,0,foo)",
        "rgba(0,0,0,1,1)",
        "hsl(0 50%%% 50%)",
        "rgb(NaN 0 0)",
        "rgba(1,2,3,inf)",
        "hsl(-inf 20% 50%)",
        "oklch(0.7 inf 45)",
        "color(srgb 0.1 0.2 NaN)",
    ] {
        assert!(parse_css_color_alpha(input).is_none(), "accepted {input}");
    }
}

fn color(input: &str) -> SrgbColor {
    parse_css_color(input).expect(input)
}

#[test]
fn blend_over_boundaries() {
    for (alpha, expected) in [
        (0.0, color("#00f")),
        (
            0.25,
            SrgbColor {
                r: 0.25,
                g: 0.0,
                b: 0.75,
            },
        ),
        (1.0, color("#f00")),
    ] {
        assert_eq!(
            super::blend_over(color("#f00"), alpha, color("#00f")),
            expected,
            "alpha {alpha}"
        );
    }
}

#[test]
fn cvd_collision_boundaries() {
    for (a, b, collision) in [
        ("#d62728", "#2ca02c", true),
        ("#222", "#222", false),
        ("#000", "#fff", false),
    ] {
        assert_eq!(
            !super::cvd_collisions(color(a), color(b)).is_empty(),
            collision,
            "{a}, {b}"
        );
    }
}

#[test]
fn oversaturated_fill_boundaries() {
    for (input, expected) in [
        ("#888", false),
        ("#0072b2", false),
        ("#f00", true),
        ("#0f0", true),
    ] {
        assert_eq!(
            super::is_oversaturated_fill(color(input)),
            expected,
            "{input}"
        );
    }
}

#[test]
fn sequential_palette_boundaries() {
    let ramp = ["#440154", "#3b528b", "#21918c", "#5ec962", "#fde725"];
    let blues = ["#f7fbff", "#deebf7", "#9ecae1", "#4292c6", "#08519c"];
    for (name, colors, expected) in [
        ("empty", &[][..], false),
        ("four stops", &ramp[..4], false),
        ("viridis", &ramp[..], true),
        (
            "single-hue blues with near-white light stop",
            &blues[..],
            true,
        ),
        (
            "categorical",
            &["#f00", "#0f0", "#00f", "#ff0", "#f0f"],
            false,
        ),
    ] {
        let palette: Vec<_> = colors.iter().map(|s| color(s)).collect();
        assert_eq!(super::looks_sequential(&palette), expected, "{name}");
    }
}
