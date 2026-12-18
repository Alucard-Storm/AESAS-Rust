//! A minimal text-only PDF writer: monospaced lines on A4 pages, no dependencies.

const PER_PAGE: usize = 56;

/// Latin-1 text for a PDF string literal; anything else becomes `?`.
fn escape(line: &str) -> String {
    let mut out = String::new();
    for c in line.chars() {
        match c {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            c if (c as u32) < 256 && (c as u32) >= 160 => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out
}

pub fn text_pdf(lines: &[String]) -> Vec<u8> {
    let pages: Vec<&[String]> = if lines.is_empty() { vec![&[]] } else { lines.chunks(PER_PAGE).collect() };
    let n = pages.len();
    // 1 catalog, 2 page tree, 3 font, then a content stream and a page object per page.
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |out: &mut Vec<u8>, id: usize, body: &[u8]| {
        offsets.push(out.len());
        out.extend(format!("{id} 0 obj\n").as_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    };
    object(&mut out, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: String = (0..n).map(|i| format!("{} 0 R", 5 + 2 * i)).collect::<Vec<_>>().join(" ");
    object(&mut out, 2, format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>").as_bytes());
    object(&mut out, 3, b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>");
    for (i, page) in pages.iter().enumerate() {
        let mut stream = String::from("BT\n/F1 10 Tf\n13 TL\n50 792 Td\n");
        for line in *page {
            stream.push_str(&format!("({}) Tj T*\n", escape(line)));
        }
        stream.push_str("ET");
        object(&mut out, 4 + 2 * i, format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()).as_bytes());
        object(
            &mut out,
            5 + 2 * i,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", 4 + 2 * i)
                .as_bytes(),
        );
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_and_escaping() {
        let lines: Vec<String> = (0..120).map(|i| format!("line {i} (x) \\ é ✓")).collect();
        let pdf = text_pdf(&lines);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.trim_end().ends_with("%%EOF"));
        assert!(text.contains("/Count 3"));
        assert!(text.contains("line 0 \\(x\\) \\\\ \\351 ?"));
        assert!(text_pdf(&[]).len() > 100);
    }
}
