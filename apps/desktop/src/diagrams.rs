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
use rune::{El, Waker};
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
    let Some((state, plan)) = s.live.as_ref().and_then(|l| {
        let plan = l.diagrams.cache.fences(fences::candidate(&source)?)?;
        Some((l.diagrams.clone(), plan))
    }) else {
        return Markdown::new(source);
    };
    let mut id = DefaultHasher::new();
    owner.hash(&mut id);
    let owner = id.finish();
    let kit = k.clone();
    let palette = Palette::from_kit(k);
    Markdown::new(plan.prepare(source)).code_frame(move |raw, frame| {
        if frame.open
            || !matches!(frame.language, None | Some(fences::FRAME_LANGUAGE))
            || !plan.contains(frame.index)
        {
            return raw;
        }
        let Some(image) = state.cache.image(frame.source, palette) else {
            return raw;
        };
        let block = (owner, frame.index);
        let source_view = state.source_views.contains(&block);
        card::view(&kit, block, frame.source, image, source_view, raw)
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

    pub(crate) fn view(&self, s: &Workspace, k: &Kit) -> El {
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
            .view(k, false)
        } else {
            crate::ui::skeleton("Rendering diagram", 3, k)
        }
    }
}
