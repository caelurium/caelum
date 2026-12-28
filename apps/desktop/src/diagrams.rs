//! Inline Mermaid diagrams for the desktop's Markdown surfaces.
//! Open fences and unrenderable definitions keep their selectable code card;
//! only a completed worker result replaces it.
mod cache;
mod card;
mod fences;
mod render;
#[cfg(test)]
mod tests;

use crate::{Workspace, live::live, media};
use cache::Cache;
use render::Palette;
use rune::Waker;
use rune_kit::{Kit, Markdown};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

type Block = (u64, usize);

#[derive(Clone)]
pub(crate) struct State {
    cache: Cache,
    source_views: Rc<VecDeque<Block>>,
}

impl Default for State {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}

impl State {
    pub(crate) fn new(wake: Waker) -> Self {
        Self {
            cache: Cache::new(wake),
            source_views: Default::default(),
        }
    }

    pub(crate) fn poll(&self) -> bool {
        self.cache.poll()
    }

    pub(crate) fn trim(&self, commit: u64) {
        self.cache.trim(commit, media::WARM_BYTES);
    }

    fn toggle(&mut self, block: Block) {
        let views = Rc::make_mut(&mut self.source_views);
        if let Some(at) = views.iter().position(|&key| key == block) {
            views.remove(at);
        } else {
            if views.len() == 128 {
                views.pop_front();
            }
            views.push_back(block);
        }
    }
}

pub(crate) fn may_contain(markdown: &str) -> bool {
    fences::candidate(markdown).is_some()
}

pub(crate) fn linked(markdown: Markdown, owner: caelum_core::application::FeedSession) -> Markdown {
    let primary = owner.clone();
    markdown
        .on_link_tx(move |s: &mut Workspace, url, tx| {
            crate::panels::open_chat_link(s, &primary, url, tx)
        })
        .on_link_secondary(move |s: &mut Workspace, url, at, tx| {
            crate::context::link(s, owner.clone(), url, at, tx)
        })
}

pub(crate) fn transcript(
    s: &Workspace,
    k: &Kit,
    pane: &str,
    index: usize,
    row: &str,
    source: impl Into<String>,
) -> Markdown {
    let session = &live(s).app.sessions[index];
    markdown(
        s,
        k,
        (
            "transcript",
            pane,
            index,
            &session.scope,
            session.remote_id.as_deref(),
            row,
        ),
        source,
    )
}

pub(crate) fn markdown(
    s: &Workspace,
    k: &Kit,
    owner: impl Hash,
    source: impl Into<String>,
) -> Markdown {
    let source = source.into();
    let diagrams = s.live.as_ref().and_then(|l| {
        let plan = l.diagrams.cache.fences(fences::candidate(&source)?)?;
        Some((l.diagrams.clone(), plan))
    });
    let mut id = DefaultHasher::new();
    owner.hash(&mut id);
    let owner = id.finish();
    let source = match &diagrams {
        Some((_, plan)) => plan.prepare(source),
        None => source,
    };
    let copy = crate::copy_feedback::CodeCopy::new(s, owner);
    let diff = copy.clone();
    let diff_kit = k.clone();
    let doc = crate::ui::markdown::document(source).diff_frame(move |raw, frame| {
        let action = diff.button(&diff_kit, "diff", frame.index, frame.source, "Copy code");
        crate::ui::markdown::frame(&diff_kit, Some("diff"), action, raw)
    });
    let kit = k.clone();
    // Rune returns ready equations before code_frame; only their source fallback needs a card.
    doc.code_frame(move |raw, frame| {
        if let Some((state, plan)) = &diagrams
            && !frame.open
            && matches!(frame.language, None | Some(fences::FRAME_LANGUAGE))
            && plan.contains(frame.index)
            && let Some(image) = state.cache.image(frame.source, Palette::from_kit(&kit))
        {
            let block = (owner, frame.index);
            let source_view = state.source_views.contains(&block);
            return card::view(&kit, block, frame.source, image, source_view, &copy);
        }
        let language = match frame.language {
            Some(fences::FRAME_LANGUAGE) => Some("mermaid"),
            other => other,
        };
        let action = copy.button(&kit, "block", frame.index, frame.source, "Copy code");
        crate::ui::markdown::frame(&kit, language, action, raw)
    })
}

pub(crate) struct Preview {
    source: Rc<str>,
    viewport: media::Viewport,
}

pub(crate) fn inspect(s: &mut Workspace, source: Rc<str>) {
    let l = crate::live::live_mut(s);
    crate::panels::visit(l, crate::panels::Placement::Detail, |p| {
        p.open_diagram(Preview::new(source))
    });
}

impl Preview {
    fn new(source: Rc<str>) -> Self {
        Self {
            source,
            viewport: Default::default(),
        }
    }

    pub(crate) fn view(&self, s: &Workspace, k: &Kit) -> crate::panels::Content {
        if let Some(rendered) = live(s)
            .diagrams
            .cache
            .image(&self.source, Palette::from_kit(k))
        {
            media::Picture::new(
                "Mermaid diagram",
                rendered.image,
                self.viewport.clone(),
                rendered.scale,
                Some(self.source.clone()),
            )
            .view(s, k, false)
        } else {
            crate::ui::skeleton("Rendering diagram", 3, k).into()
        }
    }
}
