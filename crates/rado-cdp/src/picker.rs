//! Lets a person point at elements in the browser's window.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

use crate::cdp::{dom, overlay, runtime};
use crate::error::Result;
use crate::frame::Frame;
use crate::handles::{ElementHandle, call_function};
use crate::page::Page;
use crate::transport::Session;

/// How soon iframes in processes of their own take part, once they are there.
const OFTEN: Duration = Duration::from_millis(300);

/// Outlines what is under the mouse, and tells what is clicked. The page itself hears nothing of the
/// mouse meanwhile, and its document stays as it is: this is the browser's own inspector. It
/// must be ended with [`Picker::stop`].
pub struct Picker {
    page: Page,
    /// By the session's id: what listens to it.
    listening: HashMap<String, (Arc<dyn Session>, JoinHandle<()>)>,
    picked: UnboundedReceiver<Picked>,
    sender: UnboundedSender<Picked>,
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Picked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picked").field("node", &self.node).finish()
    }
}

/// Something that was clicked.
pub struct Picked {
    session: Arc<dyn Session>,
    node: i64,
}

impl Picker {
    pub(crate) async fn start(page: &Page) -> Result<Self> {
        let (sender, picked) = unbounded_channel();
        let mut picker = Self {
            page: page.clone(),
            listening: HashMap::new(),
            picked,
            sender,
        };
        picker.listen().await?;
        Ok(picker)
    }

    /// Listens to the sessions of the page that are new.
    async fn listen(&mut self) -> Result<()> {
        let sessions = self.page.sessions();
        let ids: Vec<_> = sessions.iter().map(id_of).collect();
        self.listening.retain(|id, (_, task)| {
            let is_there = ids.contains(id);
            if !is_there {
                task.abort();
            }
            is_there
        });
        for (session, id) in sessions.into_iter().zip(ids) {
            if self.listening.contains_key(&id) {
                continue;
            }
            let mut events = session.events::<overlay::InspectNodeRequestedEvent>();
            session.send(&dom::EnableParams::default()).await?;
            session.send(&overlay::EnableParams::default()).await?;
            let mode = overlay::InspectMode::SearchForNode;
            session.send(&inspect(mode)).await?;
            let (sender, of) = (self.sender.clone(), session.clone());
            let task = tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    let picked = Picked {
                        session: of.clone(),
                        node: event.backend_node_id,
                    };
                    if sender.send(picked).is_err() {
                        return;
                    }
                }
            });
            self.listening.insert(id, (session, task));
        }
        Ok(())
    }

    /// Waits for the next click. Nothing is lost when this is dropped.
    pub async fn next(&mut self) -> Picked {
        loop {
            tokio::select! {
                Some(picked) = self.picked.recv() => return picked,
                () = tokio::time::sleep(OFTEN) => {
                    // A session may end at any time.
                    let _ = self.listen().await;
                }
            }
        }
    }

    /// Gives the mouse back to the page.
    pub async fn stop(mut self) {
        for (_, (session, task)) in self.listening.drain() {
            task.abort();
            // It may have ended.
            let _ = session.send(&inspect(overlay::InspectMode::None)).await;
            let _ = session.send(&overlay::DisableParams::default()).await;
            let _ = session.send(&dom::DisableParams::default()).await;
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        for (_, task) in self.listening.values() {
            task.abort();
        }
    }
}

impl Picked {
    /// The element, and the frame it is in. That of a closed shadow root is the element that has it,
    /// since nothing else can be found again.
    pub async fn element(&self, page: &Page) -> Result<Option<(Frame, ElementHandle)>> {
        let session = &self.session;
        let mut found = self.reachable(self.resolve().await?).await?;
        if found.is_none() {
            found = self.reachable(self.drawn_by().await?).await?;
        }
        let Some((element, document)) = found else {
            return Ok(None);
        };
        let wanted = document.backend_node_id().await?;
        for frame in page.frames() {
            if id_of(&frame.session()) != id_of(session) {
                continue;
            }
            // One may be on its way out.
            let Ok(object) = frame.evaluate_raw("document", false).await else {
                continue;
            };
            let Some(object_id) = object.object_id else {
                continue;
            };
            let document = ElementHandle::new(session.clone(), object_id);
            if document
                .backend_node_id()
                .await
                .is_ok_and(|id| id == wanted)
            {
                return Ok(Some((frame, element)));
            }
        }
        Ok(None)
    }
}

impl Picked {
    /// What scripts can have of the node.
    async fn resolve(&self) -> Result<Option<ElementHandle>> {
        let params = dom::ResolveNodeParams {
            backend_node_id: Some(self.node),
            ..Default::default()
        };
        let object = self.session.send(&params).await?.object;
        let of = |id| ElementHandle::new(self.session.clone(), id);
        Ok(object.object_id.map(of))
    }

    /// The element of a node that can be found again, and its document. What is only drawn, such as
    /// `::before`, has none.
    async fn reachable(
        &self,
        node: Option<ElementHandle>,
    ) -> Result<Option<(ElementHandle, ElementHandle)>> {
        let Some(node) = node else { return Ok(None) };
        let element = node.derive(REACHABLE).await?;
        let document = node.derive("function() { return this.ownerDocument; }");
        Ok(element.zip(document.await?))
    }

    /// The element whose style draws what was clicked, which is the one that the document has there.
    async fn drawn_by(&self) -> Result<Option<ElementHandle>> {
        let params = dom::GetContentQuadsParams {
            backend_node_id: Some(self.node),
            ..Default::default()
        };
        let quads = self.session.send(&params).await?.quads;
        let Some(quad) = quads.first().filter(|quad| quad.len() == 8) else {
            return Ok(None);
        };
        let middle = |from: usize| quad.iter().skip(from).step_by(2).sum::<f64>() / 4.0;
        let script = "function(x, y) {
            let found = null;
            for (let root = this; root; ) {
                const inner = root.elementFromPoint(x, y);
                if (!inner || inner === found) break;
                found = inner;
                if (/^i?frame$/.test(found.localName) && found.contentDocument) {
                    const { left, top } = found.getBoundingClientRect();
                    [x, y] = [x - left - found.clientLeft, y - top - found.clientTop];
                    root = found.contentDocument;
                } else root = found.shadowRoot;
            }
            return found;
        }";
        let params = runtime::EvaluateParams {
            expression: "document".to_owned(),
            ..Default::default()
        };
        let Some(document) = self.session.send(&params).await?.result.object_id else {
            return Ok(None);
        };
        let document = ElementHandle::new(self.session.clone(), document);
        let place = [middle(0).into(), middle(1).into()];
        document.derive_with(script, &place).await
    }
}

const REACHABLE: &str = "function() {
    let element = this;
    while (element && element.nodeType !== 1) element = element.parentNode;
    for (let inner = element; inner; ) {
        const root = inner.getRootNode();
        inner = root.host;
        if (inner && root.mode === 'closed') element = inner;
    }
    return element;
}";

impl ElementHandle {
    /// What `function` returns, if that is a node.
    async fn derive(&self, function: &str) -> Result<Option<Self>> {
        self.derive_with(function, &[]).await
    }

    async fn derive_with(&self, function: &str, args: &[Value]) -> Result<Option<Self>> {
        let object = call_function(&self.session, &self.object_id, function, args, false, false);
        let object_id = object.await?.object_id;
        Ok(object_id.map(|id| Self::new(self.session.clone(), id)))
    }

    async fn backend_node_id(&self) -> Result<i64> {
        let params = dom::DescribeNodeParams {
            object_id: Some(self.object_id.clone()),
            ..Default::default()
        };
        Ok(self.session.send(&params).await?.node.backend_node_id)
    }
}

fn id_of(session: &Arc<dyn Session>) -> String {
    session.session_id().unwrap_or_default().to_owned()
}

fn inspect(mode: overlay::InspectMode) -> overlay::SetInspectModeParams {
    let color = |a| dom::RGBA {
        r: 230,
        g: 0,
        b: 115,
        a: Some(a),
    };
    overlay::SetInspectModeParams {
        mode,
        highlight_config: Some(overlay::HighlightConfig {
            show_info: Some(true),
            show_accessibility_info: Some(false),
            content_color: Some(color(0.15)),
            border_color: Some(color(1.0)),
            ..Default::default()
        }),
    }
}
