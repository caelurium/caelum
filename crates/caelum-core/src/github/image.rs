use super::{pull_request_url, validate_head};
use reqwest::{blocking::Client, redirect::Policy, Url};
use std::time::Duration;

/// Only an explicit raw GitHub image from the revision being reviewed may
/// load automatically. Other Markdown destinations stay user-opened links.
pub struct ReviewImage(Url);

impl ReviewImage {
    pub fn new(pr: &str, head: &str, source: &str) -> Option<Self> {
        let pr = pull_request_url(pr).ok()?;
        validate_head(head).ok()?;
        let image = Url::parse(source).ok()?;
        let repository = pr.path().rsplit_once("/pull/")?.0;
        if pr.host_str()? != "github.com"
            || image.scheme() != "https"
            || image.host_str()? != "raw.githubusercontent.com"
            || image.port().is_some()
            || !image.username().is_empty()
            || image.password().is_some()
            || image.query().is_some()
            || image.fragment().is_some()
            || !image.path().starts_with(&format!("{repository}/{head}/"))
        {
            return None;
        }
        Some(Self(image))
    }

    pub fn fetch(self) -> Option<Vec<u8>> {
        let response = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .ok()?
            .get(self.0)
            .send()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let bytes = crate::images::read(response).ok()?;
        crate::images::raster_mime(&bytes)?;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_previews_are_scoped_to_the_repository_and_head() {
        let head = "a".repeat(40);
        let pr = "https://github.com/example/desktop/pull/42";
        let src = format!("https://raw.githubusercontent.com/example/desktop/{head}/image.png");
        assert!(ReviewImage::new(pr, &head, &src).is_some());
        for other in [
            src.replace("desktop", "other"),
            src.replace(&head, "main"),
            src.replace("https:", "http:"),
            src.replace(".com/", ".com.example.net/"),
            src.replace(".com/", ".com:444/"),
            src.replace("image.png", "../other/image.png"),
            format!("{src}?token=private"),
        ] {
            assert!(ReviewImage::new(pr, &head, &other).is_none());
        }
        assert!(ReviewImage::new(&pr.replace("github.com", "git.example"), &head, &src).is_none());
    }
}
