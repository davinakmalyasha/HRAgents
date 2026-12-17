//! CV transcription: documents_text extraction (txt/pdf/docx) + the Node
//! harness profile-field heuristics, with the Node caps (8 MB file,
//! 200k chars, bounded PDF inflate).

use crate::error::ApiError;
use crate::models::{MAX_CV_BYTES, MAX_CV_CHARS, truncate_chars};
use serde_json::{Map, Value, json};
use std::io::Read;

#[derive(Debug)]
pub struct ExtractOutcome {
    pub parser: String,
    pub text: String,
    pub fields: Value,
}

const UNREADABLE: &str =
    "teks CV tidak terbaca — PDF mungkin hasil pindai (gambar) atau kosong; coba berkas .txt";

pub fn extract_from_text(_filename: &str, text: &str) -> ExtractOutcome {
    let normalized = truncate_chars(text, MAX_CV_CHARS);
    ExtractOutcome {
        parser: "txt".to_owned(),
        fields: extract_profile_fields(&normalized),
        text: normalized,
    }
}

pub fn extract_from_bytes(filename: &str, bytes: &[u8]) -> Result<ExtractOutcome, ApiError> {
    if bytes.len() > MAX_CV_BYTES {
        return Err(ApiError::new(413, "file CV melebihi batas 8 MB"));
    }
    if bytes.is_empty() {
        return Err(ApiError::new(422, UNREADABLE));
    }
    let ext = filename
        .rsplit('.')
        .next()
        .filter(|part| !part.is_empty() && *part != filename)
        .map(str::to_lowercase)
        .unwrap_or_default();
    if ext == "pdf" && pdf_inflated_stream_exceeds(bytes, MAX_CV_BYTES) {
        return Err(ApiError::new(422, UNREADABLE));
    }
    let parser = match ext.as_str() {
        "txt" | "md" | "markdown" | "text" | "csv" => "txt",
        "pdf" => "pdf",
        "docx" => "docx",
        other => {
            return Err(ApiError::bad_request(format!(
                "jenis berkas tidak didukung (.{}) — gunakan .txt, .pdf, atau .docx",
                if other.is_empty() { "?" } else { other }
            )));
        }
    };
    match hragents_agents::documents_text::extract_text(filename, bytes) {
        Ok(text) => {
            let normalized = truncate_chars(text.trim_end_matches('\n'), MAX_CV_CHARS);
            if normalized.trim().is_empty() {
                return Err(ApiError::new(422, UNREADABLE));
            }
            Ok(ExtractOutcome {
                parser: parser.to_owned(),
                fields: extract_profile_fields(&normalized),
                text: normalized,
            })
        }
        Err(hragents_agents::AgentError::UnsupportedType(other)) => {
            Err(ApiError::bad_request(format!(
                "jenis berkas tidak didukung (.{}) — gunakan .txt, .pdf, atau .docx",
                if other.is_empty() { "?" } else { &other }
            )))
        }
        Err(_) => Err(ApiError::new(422, UNREADABLE)),
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from > haystack.len() - needle.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|pos| pos + from)
}

/// Bounded inflate per PDF stream, mirroring the Node extractor: a stream
/// inflating past the cap is skipped (here: treated as unreadable) instead
/// of materialising an unbounded string.
fn pdf_inflated_stream_exceeds(bytes: &[u8], cap: usize) -> bool {
    let mut cursor = 0_usize;
    let mut streams = 0;
    while streams < 60 {
        let Some(at) = find_subslice(bytes, b"stream", cursor) else {
            break;
        };
        let mut start = at + b"stream".len();
        if bytes.get(start) == Some(&0x0d) && bytes.get(start + 1) == Some(&0x0a) {
            start += 2;
        } else if matches!(bytes.get(start), Some(&0x0a) | Some(&0x0d)) {
            start += 1;
        }
        let Some(end) = find_subslice(bytes, b"endstream", start) else {
            break;
        };
        let chunk = &bytes[start..end];
        if inflated_len_exceeds(chunk, cap) {
            return true;
        }
        streams += 1;
        cursor = end + b"endstream".len();
    }
    false
}

fn inflated_len_exceeds(chunk: &[u8], cap: usize) -> bool {
    let zlib = flate2::read::ZlibDecoder::new(chunk);
    let mut out = Vec::new();
    if zlib.take((cap + 1) as u64).read_to_end(&mut out).is_ok() && out.len() > cap {
        return true;
    }
    let deflate = flate2::read::DeflateDecoder::new(chunk);
    let mut out = Vec::new();
    if deflate.take((cap + 1) as u64).read_to_end(&mut out).is_ok() && out.len() > cap {
        return true;
    }
    false
}

fn clean_field(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&joined, 200)
}

fn strip_prefix_ci<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&line[prefix.len()..])
    } else {
        None
    }
}

fn labeled_value(lines: &[&str], prefixes: &[&str]) -> Option<String> {
    for line in lines {
        for prefix in prefixes {
            if let Some(rest) = strip_prefix_ci(line, prefix) {
                let rest = rest.trim_start();
                if let Some(after) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('-')) {
                    let value = clean_field(after);
                    if !value.is_empty() {
                        return Some(value);
                    }
                }
            }
        }
    }
    None
}

fn find_email(text: &str) -> Option<String> {
    let bytes: Vec<char> = text.chars().collect();
    for (i, &c) in bytes.iter().enumerate() {
        if c != '@' {
            continue;
        }
        let is_local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
        let is_domain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
        let mut start = i;
        while start > 0 && is_local(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < bytes.len() && is_domain(bytes[end]) {
            end += 1;
        }
        if start == i || end == i + 1 {
            continue;
        }
        let candidate: String = bytes[start..end].iter().collect();
        let candidate = candidate.trim_end_matches(['.', '-']);
        if let Some((_, tld)) = candidate.rsplit_once('.')
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic())
        {
            return Some(candidate.to_lowercase());
        }
    }
    None
}

fn find_phone_fallback(text: &str) -> Option<String> {
    let stripped: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.' && *c != '-')
        .collect();
    let chars: Vec<char> = stripped.chars().collect();
    let starts_at = |i: usize, pat: &str| -> bool {
        let p: Vec<char> = pat.chars().collect();
        chars.len() >= i + p.len() && chars[i..i + p.len()] == p[..]
    };
    let digit_run = |from: usize| -> usize {
        let mut n = 0;
        while from + n < chars.len() && chars[from + n].is_ascii_digit() && n < 13 {
            n += 1;
        }
        n
    };
    for i in 0..chars.len() {
        for (pat, digits_from) in [("+62", 3_usize), ("62", 2), ("0", 1)] {
            if starts_at(i, pat)
                && chars.get(i + digits_from) == Some(&'8')
                && digit_run(i + digits_from + 1) >= 7
            {
                let take = digits_from + 1 + digit_run(i + digits_from + 1);
                return Some(chars[i..i + take].iter().collect());
            }
        }
    }
    None
}

fn find_major_s1(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut search_from = 0;
    while let Some(rel) = find_subslice(bytes, b"S1 ", search_from) {
        let boundary_ok = rel == 0 || {
            let prev = bytes[rel - 1] as char;
            !prev.is_ascii_alphanumeric()
        };
        if boundary_ok {
            let rest = &text[rel + 3..];
            let mut capture_end = 0;
            for (idx, ch) in rest.char_indices() {
                if ch == ',' || ch == '\n' {
                    capture_end = idx;
                    break;
                }
                if !(ch.is_ascii_alphabetic() || ch == '&' || ch == '/' || ch == ' ') {
                    capture_end = idx;
                    break;
                }
                capture_end = idx + ch.len_utf8();
            }
            let capture = &rest[..capture_end];
            let first_ok = capture
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase());
            if first_ok && (3..=40).contains(&capture.chars().count()) {
                return Some(clean_field(capture));
            }
        }
        search_from = rel + 3;
    }
    None
}

fn parse_accreditation(raw: &str) -> Option<String> {
    let lower = raw.to_lowercase();
    if lower.starts_with("unggul") {
        return Some("Unggul".to_owned());
    }
    match lower.chars().next() {
        Some('a') => Some("A".to_owned()),
        Some('b') => Some("B".to_owned()),
        Some('c') => Some("C".to_owned()),
        _ => None,
    }
}

fn find_accreditation(text: &str, lines: &[&str]) -> Option<String> {
    if let Some(value) = labeled_value(lines, &["akreditasi"])
        && let Some(parsed) = parse_accreditation(&value)
    {
        return Some(parsed);
    }
    let lower = text.to_lowercase();
    let mut from = 0;
    while let Some(rel) = find_subslice(lower.as_bytes(), b"akreditasi", from) {
        let rest = lower[rel + "akreditasi".len()..].trim_start_matches([' ', ':', '=']);
        if let Some(parsed) = parse_accreditation(rest.trim_start()) {
            return Some(parsed);
        }
        from = rel + 1;
    }
    None
}

fn find_gpa(text: &str) -> Option<f64> {
    let lower = text.to_lowercase();
    for needle in ["ipk", "gpa"] {
        let mut from = 0;
        while let Some(rel) = find_subslice(lower.as_bytes(), needle.as_bytes(), from) {
            let rest = lower[rel + needle.len()..].trim_start_matches([' ', ':', '=']);
            let bytes: Vec<char> = rest.chars().collect();
            if !bytes.is_empty()
                && ('0'..='4').contains(&bytes[0])
                && matches!(bytes.get(1), Some('.') | Some(','))
            {
                let frac_len = bytes[2..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count()
                    .min(2);
                if frac_len >= 1 {
                    let num_str: String = std::iter::once(bytes[0])
                        .chain(std::iter::once('.'))
                        .chain(bytes[2..2 + frac_len].iter().copied())
                        .collect();
                    if let Ok(num) = num_str.parse::<f64>()
                        && (0.0..=4.0).contains(&num)
                    {
                        return Some((num * 100.0).round() / 100.0);
                    }
                }
            }
            from = rel + needle.len();
        }
    }
    None
}

fn digits_at(chars: &[char], start: usize, max: usize) -> Option<(i64, usize)> {
    let mut value: i64 = 0;
    let mut count = 0;
    while start + count < chars.len() && chars[start + count].is_ascii_digit() && count < max {
        value = value * 10 + i64::from(chars[start + count] as u32 - '0' as u32);
        count += 1;
    }
    if count > 0 {
        Some((value, count))
    } else {
        None
    }
}

fn skip_spaces(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    i
}

fn starts_with_at(chars: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(offset, c)| chars.get(i + offset) == Some(&c))
}

fn find_experience(text: &str) -> Option<i64> {
    let lower = text.to_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    // pengalaman [(bulan)] [:-] N [bulan|tahun]
    let mut from = 0;
    while let Some(rel) = find_subslice(lower.as_bytes(), b"pengalaman", from) {
        let start = lower[..rel].chars().count() + "pengalaman".len();
        let mut i = skip_spaces(&chars, start);
        if starts_with_at(&chars, i, "(bulan)") {
            i += "(bulan)".len();
        } else if starts_with_at(&chars, i, "bulan") {
            i += "bulan".len();
        }
        i = skip_spaces(&chars, i);
        if matches!(chars.get(i), Some(':') | Some('-')) {
            i += 1;
        }
        i = skip_spaces(&chars, i);
        if let Some((value, count)) = digits_at(&chars, i, 3) {
            let after = skip_spaces(&chars, i + count);
            let years = starts_with_at(&chars, after, "tahun");
            let _ = starts_with_at(&chars, after, "bulan");
            return Some(if years { value * 12 } else { value });
        }
        from = rel + "pengalaman".len();
    }
    // N tahun pengalaman
    if let Some(months) = find_duration_before(&chars, "tahun pengalaman", 2) {
        return Some(months * 12);
    }
    // N bulan pengalaman
    if let Some(months) = find_duration_before(&chars, "bulan pengalaman", 3) {
        return Some(months);
    }
    None
}

fn find_duration_before(chars: &[char], suffix: &str, max_digits: usize) -> Option<i64> {
    let suffix_chars: Vec<char> = suffix.chars().collect();
    let text: String = chars.iter().collect();
    let mut from = 0;
    while let Some(rel) = find_subslice(text.as_bytes(), suffix.as_bytes(), from) {
        let char_pos = text[..rel].chars().count();
        let mut start = char_pos;
        while start > 0 && chars[start - 1] == ' ' {
            start -= 1;
        }
        let mut digits_start = start;
        while digits_start > 0 && chars[digits_start - 1].is_ascii_digit() {
            digits_start -= 1;
        }
        let digit_count = start - digits_start;
        if digit_count >= 1 && digit_count <= max_digits {
            let value: i64 = chars[digits_start..start]
                .iter()
                .map(|c| i64::from(*c as u32 - '0' as u32))
                .fold(0, |acc, d| acc * 10 + d);
            return Some(value);
        }
        let _ = &suffix_chars;
        from = rel + suffix.len();
    }
    None
}

pub fn extract_profile_fields(text: &str) -> Value {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let mut fields = Map::new();
    let mut set = |key: &str, value: Value| {
        fields.insert(key.to_owned(), value);
    };

    if let Some(v) = labeled_value(&lines, &["nama lengkap", "nama", "full name"]) {
        set("full_name", json!(v));
    }
    if let Some(v) = find_email(text) {
        set("email", json!(v));
    }
    let phone = labeled_value(
        &lines,
        &[
            "telepon", "phone", "telp", "no hp", "no. hp", "hp", "whatsapp", "wa",
        ],
    )
    .or_else(|| find_phone_fallback(text));
    if let Some(v) = phone {
        set("phone", json!(clean_field(&v)));
    }
    if let Some(v) = labeled_value(&lines, &["alamat", "address"]) {
        set("address", json!(v));
    }
    if let Some(v) = labeled_value(&lines, &["headline"]) {
        set("headline", json!(v));
    }
    let major = labeled_value(&lines, &["jurusan", "program studi", "prodi", "major"])
        .or_else(|| find_major_s1(text));
    if let Some(v) = major {
        set("major", json!(v));
    }
    let university = labeled_value(
        &lines,
        &["universitas", "university", "perguruan tinggi", "kampus"],
    )
    .or_else(|| {
        lines
            .iter()
            .find(|line| {
                line.chars().count() <= 80
                    && ["Universitas", "Institut", "Sekolah Tinggi", "Politeknik"]
                        .iter()
                        .any(|kw| line.contains(kw))
            })
            .map(|line| clean_field(line))
    });
    if let Some(v) = university {
        set("university", json!(v));
    }
    if let Some(v) = find_accreditation(text, &lines) {
        set("accreditation", json!(v));
    }
    if let Some(v) = find_gpa(text) {
        set("gpa", json!(v));
    }
    if let Some(v) = find_experience(text) {
        set("experience_months", json!(v));
    }
    Value::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CV01: &str = include_str!("../seed/cvs/CV-01.txt");

    #[test]
    fn cv01_fields_match_seed() {
        let fields = extract_profile_fields(CV01);
        assert_eq!(fields["full_name"], "Budi Santoso");
        assert_eq!(fields["email"], "budi.santoso01@example.com");
        assert_eq!(fields["major"], "Informatika");
        assert_eq!(fields["university"], "Universitas Indonesia");
        assert_eq!(fields["gpa"], 3.75);
        assert_eq!(fields["accreditation"], "Unggul");
        assert_eq!(fields["experience_months"], 36);
    }

    #[test]
    fn prefixed_labels_in_seed_cv_parse() {
        // Seed CVs use "Nama:"/"Telepon:"/"Alamat:" labels.
        let fields = extract_profile_fields(CV01);
        assert_eq!(fields["phone"], "0812-6011-4482");
        assert_eq!(fields["address"], "Jl. Ahmad Yani No. 134, Jakarta Timur");
        assert_eq!(
            fields["headline"],
            "Insinyur perangkat lunak fokus API web dan layanan backend"
        );
    }

    #[test]
    fn extract_from_bytes_txt_and_unsupported() {
        let out = extract_from_bytes("CV-01.txt", CV01.as_bytes()).unwrap();
        assert_eq!(out.parser, "txt");
        assert!(out.text.contains("Budi Santoso"));
        let err = extract_from_bytes("foto.png", b"nope").unwrap_err();
        assert_eq!(err.status, 400);
        let err = extract_from_bytes("kosong.txt", b"  \n ").unwrap_err();
        assert_eq!(err.status, 422);
    }

    #[test]
    fn pdf_bomb_stream_is_detected() {
        use flate2::{Compression, write::ZlibEncoder};
        use std::io::Write as _;
        let payload = format!("BT ({}) Tj ET", "x".repeat(9 * 1024 * 1024));
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n1 0 obj\n<< /Length 1 >>\nstream\n");
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        assert!(pdf_inflated_stream_exceeds(&pdf, MAX_CV_BYTES));
        let err = extract_from_bytes("bom.pdf", &pdf).unwrap_err();
        assert_eq!(err.status, 422);
    }
}
