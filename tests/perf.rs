use std::{fmt::Write as _, hint::black_box, time::Instant};

use baca::html::{process_html_content, strip_sentinels};

fn generate_heavy_chapter(paragraphs: usize) -> String {
    let mut html = String::with_capacity(paragraphs * 300);
    html.push_str(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head>
    <style>
        body { font-family: serif; line-height: 1.5; }
        .indent { text-indent: 1.5em; margin: 0; }
    </style>
</head>
<body>"#,
    );

    for i in 0..paragraphs {
        let _ = write!(
            html,
            r#"<p class="indent">Paragraph {i}: &ldquo;Testing <em>inline</em> <strong>formatting</strong>, &mdash; entities, &amp; nested <span>spans</span> across a large EPUB chapter with UTF-8 text like café and naïve.&rdquo;</p>"#
        );
    }

    html.push_str("</body></html>");
    html
}

#[test]
#[ignore = "run manually: cargo test --release --test perf -- --ignored --nocapture"]
fn bench_html_parser_throughput() {
    let payload = generate_heavy_chapter(3_000);
    let bytes = payload.len();
    let iterations = 100;

    for _ in 0..10 {
        let parsed = process_html_content(black_box(&payload));
        black_box(strip_sentinels(black_box(&parsed)));
    }

    let start = Instant::now();
    for _ in 0..iterations {
        let parsed = process_html_content(black_box(&payload));
        black_box(strip_sentinels(black_box(&parsed)));
    }
    let elapsed = start.elapsed();

    let avg_ms = elapsed.as_secs_f64() * 1000.0 / f64::from(iterations);
    let mb_per_sec =
        (bytes as f64 * f64::from(iterations)) / (1024.0 * 1024.0) / elapsed.as_secs_f64();

    println!(
        "Parsed + stripped {:.2} KB x {} iterations in {:.2?} (avg: {:.3} ms/chapter | {:.1} MB/s)",
        bytes as f64 / 1024.0,
        iterations,
        elapsed,
        avg_ms,
        mb_per_sec
    );

    assert!(
        avg_ms < 25.0,
        "HTML parser regression: {avg_ms:.3} ms per chapter"
    );
}
