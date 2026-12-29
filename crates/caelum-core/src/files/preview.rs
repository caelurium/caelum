//! File tabs can show binary data. Search and paste still use text-only reads.
use super::{
    bounded_bytes, resolve_project_path, try_text_preview, validate_external, Project,
    MAX_TEXT_FILE_BYTES,
};
use crate::{application::TaskReply, images};
use std::path::Path;

pub(crate) fn pdf(path: &str) -> bool {
    cfg!(target_os = "macos")
        && Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub(crate) fn limit(path: &str) -> usize {
    if pdf(path) || images::is_raster_path(path) {
        images::MAX_IMAGE_BYTES as usize
    } else {
        MAX_TEXT_FILE_BYTES
    }
}

pub(crate) fn local(project: &str, path: &str) -> Result<TaskReply, String> {
    let file = if Path::new(path).is_absolute() {
        if crate::remote::native::checkout_id(project).is_some() {
            return Err("External paths are unavailable for remote checkouts".into());
        }
        validate_external(Path::new(path)).map_err(|e| e.to_string())?;
        path.into()
    } else {
        let project = Project::open(project).map_err(|e| e.to_string())?;
        resolve_project_path(&project, path, false).map_err(|e| e.to_string())?
    };
    let (bytes, size) = bounded_bytes(&file, path, limit(path)).map_err(|e| e.to_string())?;
    decode(path, bytes, size)
}

pub(crate) fn decode(path: &str, bytes: Vec<u8>, size: u64) -> Result<TaskReply, String> {
    if images::is_raster_path(path) {
        return images::data_url(bytes.as_slice()).map(TaskReply::Image);
    }
    let binary = |bytes: &[u8]| TaskReply::Binary {
        size,
        prefix: bytes[..bytes.len().min(1024)].to_vec(),
    };
    #[cfg(target_os = "macos")]
    if pdf(path) {
        return Ok(
            if bytes.starts_with(b"%PDF-")
                && size <= images::MAX_IMAGE_BYTES
                && bytes.len() as u64 == size
            {
                first_page(&bytes)
                    .map(TaskReply::PdfPage)
                    .unwrap_or_else(|| binary(&bytes))
            } else {
                binary(&bytes)
            },
        );
    }
    let preview = match bytes.get(..2) {
        Some([0xff, 0xfe] | [0xfe, 0xff]) => {
            let little = bytes[0] == 0xff;
            let (words, remainder) = bytes[2..].as_chunks::<2>();
            let truncated = size > MAX_TEXT_FILE_BYTES as u64;
            if !remainder.is_empty() && !truncated {
                return Ok(binary(&bytes));
            }
            let mut units = words.iter().map(|&pair| {
                if little {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                }
            });
            if truncated
                && units
                    .clone()
                    .next_back()
                    .is_some_and(|u| (0xd800..=0xdbff).contains(&u))
            {
                units.next_back();
            }
            let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>() else {
                return Ok(binary(&bytes));
            };
            try_text_preview(path, size, text.into_bytes()).map_err(|_| bytes)
        }
        _ => try_text_preview(path, size, bytes),
    };
    Ok(preview
        .map(TaskReply::File)
        .unwrap_or_else(|bytes| binary(&bytes)))
}

#[cfg(target_os = "macos")]
fn first_page(bytes: &[u8]) -> Option<String> {
    use std::{
        fs,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    // Work from the bounded snapshot, never hand a path from a VM to a local tool.
    let dir = tempfile::tempdir().ok()?;
    let input = dir.path().join("document.pdf");
    let output = dir.path().join("page.png");
    fs::write(&input, bytes).ok()?;
    let mut child = Command::new("/usr/bin/sips")
        .args(["-s", "format", "png", "-Z", "1600"])
        .arg(input)
        .arg("--out")
        .arg(&output)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return images::data_url(fs::File::open(output).ok()?).ok()
            }
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_is_bounded_and_utf16_is_decoded_only_with_a_bom() {
        for bytes in [[0xff, 0xfe, 0x41, 0], [0xfe, 0xff, 0, 0x41]] {
            assert!(
                matches!(decode("a.txt", bytes.into(), 4), Ok(TaskReply::File(f)) if f.content == "A" && f.size_bytes == 4)
            );
        }
        let mut bytes = vec![0; 2048];
        bytes[1] = 255;
        assert!(
            matches!(decode("a.bin", bytes.clone(), 2048), Ok(TaskReply::Binary { size: 2048, prefix }) if prefix == bytes[..1024])
        );
        assert!(matches!(
            decode("a.txt", vec![0xff, 0xfe, 0], 3),
            Ok(TaskReply::Binary { .. })
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pdf_renders_a_png_and_broken_documents_fall_back_to_bytes() {
        use std::fmt::Write;
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = String::from("xref\n0 4\n0000000000 65535 f \n");
        for (i, body) in [
            "/Type /Catalog /Pages 2 0 R",
            "/Type /Pages /Kids [3 0 R] /Count 1",
            "/Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >>",
        ]
        .iter()
        .enumerate()
        {
            writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
            writeln!(pdf, "{} 0 obj\n<< {body} >>\nendobj", i + 1).unwrap();
        }
        let offset = pdf.len();
        writeln!(
            pdf,
            "{xref}trailer\n<< /Root 1 0 R /Size 4 >>\nstartxref\n{offset}\n%%EOF"
        )
        .unwrap();
        let size = pdf.len() as u64;
        assert!(
            matches!(decode("test.PDF",pdf.into_bytes(),size),Ok(TaskReply::PdfPage(data)) if data.starts_with("data:image/png;base64,"))
        );
        assert!(matches!(
            decode("test.pdf", vec![0; 4], 4),
            Ok(TaskReply::Binary { .. })
        ));
    }
}
