//! The assistant: a panel on the window's right where the user asks a model
//! from their OpenCode Go subscription about their papers, through their own
//! `opencode` command-line tool.
//!
//! Each chat is kept in the library's database with the papers added to it,
//! and goes on in a session of OpenCode's. A paper's text goes along with the
//! first question after it was added; the session remembers it from there.
//! Pictures pasted into a question are kept and sent with it.
//!
//! The model can search the web when the user lets it. What it is asked to
//! highlight or outline comes at the end of its answer, and Trellis makes the
//! changes (see `trellis_core::edits`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rune::{
    ClipboardContent, Color, El, Pixels, PopupItem, PopupMenu, ScrollSpec, SurfaceFit, TextEdit,
    Tx, col, el, icon, row, spacer, text, text_input,
};
use rune_kit::shell::PaneState;
use trellis_core::chat::{self, Chat, ChatId, Message, Source};
use trellis_core::edits::{self, Plan};
use trellis_core::model::PaperId;
use trellis_core::opencode::{Attachment, Catalogue, Error, Event, Model, Question, Tool};
use trellis_core::pictures::{self, Picture};
use trellis_core::places::{self, Kind, Places};
use trellis_core::store::Store;

use crate::icons;
use crate::reader::TITLE_BAR_H;
use crate::state::Trellis;
use crate::table::PaperDrag;
use crate::theme::Look;
use crate::util::{button, icon_button};

pub const WIDTH: f32 = 360.;
pub const RANGE: (f32, f32) = (300., 640.);
/// The least room the library or a PDF keeps beside the panel.
pub const MAIN_MIN: f32 = 360.;

const DRAFT: &str = "assistant-draft";
const SCROLL: &str = "assistant-scroll";
/// How often an arriving answer is drawn.
const FLUSH: Duration = Duration::from_millis(50);

/// The space on either side of the conversation.
const MARGIN: f32 = 16.;

/// The longest side, in points, of a picture in the conversation, and that of
/// one in the question being written.
const PICTURE: f32 = 220.;
const THUMBNAIL: f32 = 56.;

/// A PDF's text by page: each page's label and what is on it.
type Pages = Arc<Vec<(String, String)>>;

/// A PDF's text, read once for as long as its paper is in the chat shown.
struct PaperText {
    /// The file and its modification time it was read from.
    of: Option<(PathBuf, Option<i64>)>,
    state: TextState,
}

impl AssistantState {
    /// Keeps the text read from a PDF that moved.
    pub fn pdf_moved(&mut self, from: &Path, to: &Path) {
        for of in self.texts.values_mut().filter_map(|t| t.of.as_mut()) {
            crate::pdf_copies::follow(of, from, to);
        }
    }
}

enum TextState {
    Reading,
    Ready {
        pages: Pages,
        tokens: u64,
        /// Where the tables and the like are that answers name.
        places: Places,
    },
    Failed(String),
}

/// An answer on its way.
struct Run {
    id: u64,
    chat: ChatId,
    /// The papers that are in the chat's session once it is answered.
    papers: Vec<PaperId>,
    model: String,
    text: String,
    /// What the model is searching the web for.
    search: Option<String>,
    stop: Arc<AtomicBool>,
}

/// Whether the `opencode` tool can be asked.
pub enum Status {
    /// Not looked at yet, or not since something changed.
    Unknown,
    Checking,
    Ready(Catalogue),
    Failed(Error),
}

pub struct AssistantState {
    pub pane: PaneState,
    pub status: Status,
    /// The setting `status` was found with.
    cli: Option<PathBuf>,
    chats: Vec<Chat>,
    /// The chat shown; not among `chats` until its first question.
    chat: Chat,
    messages: Vec<Message>,
    draft: TextEdit,
    /// The pictures in the question being written, and how many pastes are
    /// still being read.
    pictures: Vec<Picture>,
    pasting: usize,
    /// The pictures shown, as they are drawn; `None` until they are decoded.
    drawn: Vec<(Arc<[u8]>, Option<Pixels>)>,
    /// Draws the formulas in answers, in the background.
    pub math: rune_kit::math::Client,
    texts: HashMap<PaperId, PaperText>,
    /// The answers shown, with their links, by what they were made from.
    linked: RefCell<HashMap<u64, String>>,
    history: bool,
    run: Option<Run>,
    next_run: u64,
    /// Why a chat's last question has no answer.
    error: Option<(ChatId, Error)>,
    /// Changes a chat's last answer asked for that could not be made, for the
    /// model to know with the next question.
    unmade: Option<(ChatId, String)>,
}

impl AssistantState {
    pub fn new(store: &Store) -> Self {
        let i = &store.settings.interface;
        let mut pane = PaneState::new(WIDTH)
            .range(RANGE.0, RANGE.1)
            .auto_collapse(false);
        if let Some(w) = i.assistant_width {
            pane = pane.with_width(w);
        }
        if !i.assistant_visible {
            pane = pane.collapsed();
        }
        Self {
            pane,
            status: Status::Unknown,
            cli: store.settings.assistant.cli.clone(),
            chats: load_chats(store),
            chat: Chat::new(Vec::new()),
            messages: Vec::new(),
            draft: TextEdit::new(""),
            pictures: Vec::new(),
            pasting: 0,
            drawn: Vec::new(),
            math: Default::default(),
            texts: HashMap::new(),
            linked: RefCell::default(),
            history: false,
            run: None,
            next_run: 0,
            error: None,
            unmade: None,
        }
    }

    /// The answer arriving in the chat shown.
    fn running_here(&self) -> Option<&Run> {
        self.run.as_ref().filter(|r| r.chat == self.chat.id)
    }

    fn reading(&self) -> bool {
        self.chat.papers.iter().any(|id| {
            self.texts
                .get(id)
                .is_none_or(|t| matches!(t.state, TextState::Reading))
        })
    }

    fn drawn(&self, picture: &Picture) -> Option<&Pixels> {
        let found = self
            .drawn
            .iter()
            .find(|(data, _)| Arc::ptr_eq(data, &picture.data))?;
        found.1.as_ref()
    }

    fn places(&self, id: PaperId) -> Option<&Places> {
        match &self.texts.get(&id)?.state {
            TextState::Ready { places, .. } => Some(places),
            _ => None,
        }
    }

    /// A finished answer with its links, made once and kept.
    fn linked(&self, text: &str, sources: &[places::Source]) -> String {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        for s in sources {
            s.paper.hash(&mut h);
        }
        let mut kept = self.linked.borrow_mut();
        // Those of chats shown before.
        if kept.len() > 2 * self.messages.len() + 8 {
            kept.clear();
        }
        kept.entry(h.finish())
            .or_insert_with(|| places::link(text, sources))
            .clone()
    }

    /// The papers of the chat shown that answers can link into.
    fn sources(&self) -> Vec<places::Source<'_>> {
        let papers = self.chat.papers.iter();
        papers
            .filter_map(|id| {
                Some(places::Source {
                    paper: *id,
                    places: self.places(*id)?,
                })
            })
            .collect()
    }

    fn models(&self) -> &[Model] {
        match &self.status {
            Status::Ready(c) => &c.models,
            _ => &[],
        }
    }

    /// The model chosen in `wanted`, or else OpenCode's own default.
    fn model(&self, wanted: &str) -> Option<&Model> {
        let Status::Ready(c) = &self.status else {
            return None;
        };
        let find = |id: &str| c.models.iter().find(|m| m.id == id);
        find(wanted)
            .or_else(|| find(c.default.as_deref()?))
            .or(c.models.first())
    }

    /// Fills the panel for headless snapshots, without asking OpenCode.
    pub fn sample(&mut self, paper: Option<PaperId>) {
        self.pane.set_open(true);
        self.status = Status::Ready(Catalogue {
            models: vec![Model {
                id: "sample".into(),
                name: "GLM-5.3".into(),
            }],
            default: None,
        });
        self.chat = Chat::new(paper.into_iter().collect());
        self.chat.title = "What is the main idea, and how is it tested?".into();
        self.chats.insert(0, self.chat.clone());
        self.messages = vec![
            Message {
                mine: true,
                text: self.chat.title.clone(),
                model: String::new(),
                pictures: Vec::new(),
            },
            Message {
                mine: false,
                text: "**The idea.** Files stay in the reader's own folders, and the library only \
                       keeps links to them (p. 1).\n\n**The test.** Two setups are compared (p. 2):\n\n\
                       1. A library that copies every PDF\n2. A library that links to them\n\n\
                       The text doesn't say how many people took part."
                    .into(),
                model: "GLM-5.3".into(),
                pictures: Vec::new(),
            },
        ];
    }

    pub fn show_history(&mut self) {
        self.history = true;
    }
}

fn load_chats(store: &Store) -> Vec<Chat> {
    store.db().chats().unwrap_or_else(|e| {
        tracing::warn!("could not read the chats: {e}");
        Vec::new()
    })
}

/// What to tell the user when the assistant can't answer.
pub fn explain(e: &Error) -> String {
    match e {
        Error::Missing => t!("The opencode command-line tool was not found. Install OpenCode, or choose where it is in Settings.").into(),
        Error::SignIn => t!("OpenCode is not signed in. Run opencode auth login in a terminal.").into(),
        Error::NoPlan => t!("OpenCode has no Go models to offer. Sign in with an account that has an OpenCode Go subscription.").into(),
        Error::Failed(why) => tf!("OpenCode could not answer: {why}", why = why),
    }
}

impl Trellis {
    pub fn toggle_assistant(&mut self, tx: &mut Tx) {
        self.assistant.pane.toggle();
        if self.assistant.pane.is_open() {
            // Whatever failed last time gets another try.
            if matches!(self.assistant.status, Status::Failed(_)) {
                self.assistant.status = Status::Unknown;
            }
            tx.focus(DRAFT, false);
        }
    }

    /// Opens the panel with these papers in the chat: the one shown while it
    /// is still empty, or else a new one.
    pub fn ask_about(&mut self, papers: &[PaperId], tx: &mut Tx) {
        if !self.assistant.pane.is_open() {
            self.toggle_assistant(tx);
        }
        if !self.assistant.messages.is_empty() {
            self.new_chat();
        }
        self.assistant.history = false;
        self.add_to_chat(papers);
        tx.focus(DRAFT, false);
    }

    fn new_chat(&mut self) {
        let a = &mut self.assistant;
        a.chat = Chat::new(Vec::new());
        a.messages.clear();
        a.history = false;
    }

    fn open_chat(&mut self, id: ChatId) {
        let Some(chat) = self.assistant.chats.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        match self.store.db().chat_messages(id) {
            Ok(messages) => {
                let a = &mut self.assistant;
                a.chat = chat;
                a.messages = messages;
                a.history = false;
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    fn confirm_delete_chat(&mut self, id: ChatId) {
        let Some(chat) = self.assistant.chats.iter().find(|c| c.id == id) else {
            return;
        };
        self.confirm(
            tf!("Delete “{title}”?", title = chat.title),
            t!("The conversation is deleted for good. Papers are not affected."),
            t!("Delete"),
            None,
            move |s, _, _| {
                if let Err(e) = s.store.db().delete_chat(id) {
                    s.error(e.to_string());
                    return;
                }
                if s.assistant.run.as_ref().is_some_and(|r| r.chat == id) {
                    s.drop_run();
                }
                s.delete_session(id);
                s.assistant.chats.retain(|c| c.id != id);
                if s.assistant.chat.id == id {
                    s.new_chat();
                    s.assistant.history = true;
                }
            },
        );
    }

    /// Deletes what OpenCode keeps of a chat.
    fn delete_session(&mut self, id: ChatId) {
        let session = self
            .assistant
            .chats
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.session.clone());
        let (Some(session), Ok(tool)) = (session, self.opencode()) else {
            return;
        };
        self.spawn(
            "delete OpenCode session",
            move || tool.delete(&session),
            |_, deleted, _| {
                if let Err(e) = deleted {
                    tracing::warn!("could not delete the OpenCode session: {e}");
                }
            },
        );
    }

    /// Reads the chats again, after a backup replaced the library.
    pub fn reload_assistant(&mut self) {
        self.drop_run();
        self.assistant.chats = load_chats(&self.store);
        self.new_chat();
    }

    // Papers in the chat

    fn add_to_chat(&mut self, papers: &[PaperId]) {
        let chat = &mut self.assistant.chat;
        for id in papers {
            if !chat.papers.contains(id) {
                chat.papers.push(*id);
            }
        }
        self.save_chat_papers();
    }

    fn remove_from_chat(&mut self, id: PaperId) {
        self.assistant.chat.papers.retain(|p| *p != id);
        self.save_chat_papers();
    }

    /// Changes a chat wherever it is held, and saves it.
    fn update_chat(&mut self, id: ChatId, f: impl Fn(&mut Chat)) {
        let a = &mut self.assistant;
        if a.chat.id == id {
            f(&mut a.chat);
        }
        let Some(saved) = a.chats.iter_mut().find(|c| c.id == id) else {
            return;
        };
        f(saved);
        let saved = saved.clone();
        if let Err(e) = self.store.db().save_chat(&saved) {
            self.error(e.to_string());
        }
    }

    fn save_chat_papers(&mut self) {
        // One without a question yet is saved with its first.
        let papers = self.assistant.chat.papers.clone();
        self.update_chat(self.assistant.chat.id, |c| c.papers = papers.clone());
    }

    /// Papers one click from the chat: the PDF being read, or else what is
    /// selected in the library; then the other open PDFs.
    fn papers_at_hand(&self) -> Vec<PaperId> {
        let mut out: Vec<PaperId> = match self.active_tab {
            Some(id) => vec![id],
            None => self.selection.clone(),
        };
        for t in &self.tabs {
            if !out.contains(&t.id) {
                out.push(t.id);
            }
        }
        out.retain(|id| !self.assistant.chat.papers.contains(id));
        out
    }

    /// Reads the PDFs of the papers in the chat, looks for the tool once,
    /// and forgets papers that are gone. Runs every frame, so it only
    /// compares until there is work.
    pub fn assistant_tick(&mut self) {
        if self.assistant.cli != self.store.settings.assistant.cli {
            self.assistant.cli = self.store.settings.assistant.cli.clone();
            self.check_opencode();
        }
        if !self.assistant.pane.is_open() {
            return;
        }
        let lib = &self.store.lib;
        let a = &mut self.assistant;
        a.chat.papers.retain(|id| lib.paper(*id).is_some());
        a.texts.retain(|id, _| a.chat.papers.contains(id));
        let mut read = Vec::new();
        for id in &a.chat.papers {
            let Some(p) = lib.paper(*id) else { continue };
            let of = p.pdf_path.clone().map(|path| (path, p.pdf_mtime));
            if a.texts.get(id).is_some_and(|t| t.of == of) {
                continue;
            }
            let state = match &of {
                Some((path, _)) => {
                    read.push((*id, path.clone(), of.clone()));
                    TextState::Reading
                }
                None => TextState::Ready {
                    pages: Arc::default(),
                    tokens: 0,
                    places: Places::default(),
                },
            };
            a.texts.insert(*id, PaperText { of, state });
        }
        for (id, path, of) in read {
            self.spawn(
                "read PDF for the assistant",
                move || {
                    trellis_pdf::text(&path, 0, usize::MAX).map(|t| {
                        let pages: Vec<(String, String)> =
                            t.pages.into_iter().map(|p| (p.name(), p.text)).collect();
                        let tokens = pages.iter().map(|(_, t)| chat::tokens(t)).sum();
                        let places = Places::new(&pages);
                        (pages, tokens, places)
                    })
                },
                move |s, read, _| {
                    let Some(t) = s.assistant.texts.get_mut(&id).filter(|t| t.of == of) else {
                        return;
                    };
                    s.assistant.linked.get_mut().clear();
                    t.state = match read {
                        Ok((pages, tokens, places)) => TextState::Ready {
                            pages: Arc::new(pages),
                            tokens,
                            places,
                        },
                        Err(e) => TextState::Failed(e),
                    };
                },
            );
        }
        if matches!(self.assistant.status, Status::Unknown) {
            self.check_opencode();
        }
        self.draw_pictures();
    }

    /// Decodes the pictures that came into view, and forgets those that left.
    fn draw_pictures(&mut self) {
        let a = &mut self.assistant;
        let sent = a.messages.iter().flat_map(|m| &m.pictures);
        let shown: Vec<&Picture> = sent.chain(&a.pictures).collect();
        a.drawn
            .retain(|(data, _)| shown.iter().any(|p| Arc::ptr_eq(data, &p.data)));
        let mut new = Vec::new();
        for p in shown {
            if !a.drawn.iter().any(|(data, _)| Arc::ptr_eq(data, &p.data)) {
                a.drawn.push((p.data.clone(), None));
                new.push(p.clone());
            }
        }
        for p in new {
            self.spawn(
                "draw a picture in the chat",
                // Sharp on screens with two pixels to the point.
                move || (p.pixels(2 * PICTURE as u32), p.data),
                |s, (pixels, data), _| {
                    let mut drawn = s.assistant.drawn.iter_mut();
                    if let Some((_, to)) = drawn.find(|(d, _)| Arc::ptr_eq(d, &data)) {
                        *to = pixels.map(|(w, h, rgba)| Pixels::from_rgba(w, h, rgba));
                    }
                },
            );
        }
    }

    /// Takes the pictures of a paste into the question. `false` leaves the
    /// paste to the text field.
    fn paste_pictures(&mut self, pasted: &ClipboardContent) -> bool {
        // Files come with their names as text and their icons as pictures.
        let files: Vec<PathBuf> = pasted
            .files()
            .iter()
            .filter(|f| Picture::is_one(f))
            .cloned()
            .collect();
        // What has text of its own, like cells of a spreadsheet, is text.
        let text = pasted.text();
        let image = pasted
            .image()
            .filter(|_| pasted.files().is_empty())
            .filter(|_| text.trim().is_empty() || pictures::is_address(text))
            .cloned();
        if files.is_empty() && image.is_none() {
            return false;
        }
        self.assistant.pasting += 1;
        self.spawn(
            "read pasted pictures",
            move || {
                let files = files.iter().map(|f| Picture::open(f));
                let image = image.iter().map(|i| Picture::new(i.png()));
                files.chain(image).collect::<Vec<_>>()
            },
            |s, read, _| {
                let a = &mut s.assistant;
                a.pasting = a.pasting.saturating_sub(1);
                let failed = read.iter().any(Option::is_none);
                a.pictures.extend(read.into_iter().flatten());
                let many = a.pictures.len() > pictures::MAX;
                a.pictures.truncate(pictures::MAX);
                if failed {
                    s.error(t!("The picture could not be read."));
                }
                if many {
                    s.error(tf!(
                        "A question can have {n} pictures at most.",
                        n = pictures::MAX
                    ));
                }
            },
        );
        true
    }

    /// Opens a paper's PDF where an answer points.
    fn open_place(&mut self, paper: PaperId, place: Option<(Kind, &str)>) {
        let found = place.and_then(|(kind, number)| {
            let place = self.assistant.places(paper)?.find(kind, number)?;
            Some((kind, place.clone()))
        });
        self.open_reader(paper);
        if let Some((kind, place)) = found {
            self.with_active_reader(|r| {
                if place.quote.is_empty() {
                    r.go_to_page(place.page);
                } else {
                    r.go_to_text(place.page, &place.quote, place.occurrence, kind.lead());
                }
            });
        }
    }

    // The tool

    fn opencode(&self) -> Result<Tool, Error> {
        let chosen = self.store.settings.assistant.cli.as_deref();
        Tool::find(chosen, &self.store.dir)
    }

    /// Finds the tool and asks it for the models it offers.
    pub fn check_opencode(&mut self) {
        let tool = match self.opencode() {
            Ok(t) => t,
            Err(e) => {
                self.assistant.status = Status::Failed(e);
                return;
            }
        };
        self.assistant.status = Status::Checking;
        self.spawn(
            "check OpenCode",
            move || (tool.catalogue(), tool),
            |s, (found, tool), _| {
                // Another tool was chosen meanwhile.
                if s.opencode().as_ref() != Ok(&tool) {
                    return;
                }
                s.assistant.status = match found {
                    Ok(c) => Status::Ready(c),
                    Err(e) => Status::Failed(e),
                };
            },
        );
    }

    // Asking

    fn can_send(&self) -> bool {
        let a = &self.assistant;
        matches!(a.status, Status::Ready(_))
            && a.run.is_none()
            && !a.reading()
            && a.pasting == 0
            && !(a.draft.text.trim().is_empty() && a.pictures.is_empty())
    }

    fn send(&mut self, tx: &mut Tx) {
        if !self.can_send() {
            return;
        }
        let question = self.assistant.draft.text.trim().to_string();
        let mut chat = self.assistant.chat.clone();
        // Named by the first question with words in it.
        let asked = &self.assistant.messages;
        if !asked.iter().any(|m| m.mine && !m.text.is_empty()) {
            chat.title = match chat::title_from(&question) {
                title if title.is_empty() => t!("Picture").into(),
                title => title,
            };
        }
        let message = Message {
            mine: true,
            text: question,
            model: String::new(),
            pictures: self.assistant.pictures.clone(),
        };
        if !self.record(chat, message) {
            return;
        }
        let mut draft = TextEdit::new("");
        draft.focused = self.assistant.draft.focused;
        self.assistant.draft = draft;
        self.assistant.pictures.clear();
        tx.scroll_to_bottom(SCROLL);
        self.ask();
    }

    /// Adds a message to a chat, which it moves to the top of the history.
    fn record(&mut self, mut chat: Chat, message: Message) -> bool {
        chat.updated = chrono::Utc::now().timestamp();
        let db = self.store.db();
        if let Err(e) = db
            .save_chat(&chat)
            .and_then(|()| db.add_chat_message(chat.id, &message))
        {
            self.error(e.to_string());
            return false;
        }
        let a = &mut self.assistant;
        a.chats.retain(|c| c.id != chat.id);
        a.chats.insert(0, chat.clone());
        if a.chat.id == chat.id {
            a.chat = chat;
            a.messages.push(message);
        }
        true
    }

    /// Sends the last question of the chat shown.
    fn ask(&mut self) {
        let tool = match self.opencode() {
            Ok(t) => t,
            Err(e) => {
                self.assistant.status = Status::Failed(e);
                return;
            }
        };
        let a = &mut self.assistant;
        let Some(model) = a.model(&self.store.settings.assistant.model).cloned() else {
            return;
        };
        let Some((question, said)) = a.messages.split_last().filter(|(q, _)| q.mine) else {
            return;
        };
        if a.run.is_some() || a.reading() {
            return;
        }
        let source = |id: &PaperId| {
            let paper = self.store.lib.paper(*id)?.clone();
            let pages = match &a.texts.get(id)?.state {
                TextState::Ready { pages, .. } => pages.clone(),
                _ => Arc::default(),
            };
            Some(Source { paper, pages })
        };
        let (given, new): (Vec<PaperId>, Vec<PaperId>) = a
            .chat
            .papers
            .iter()
            .partition(|id| a.chat.given.contains(id));
        let pages: Vec<edits::Source> = a
            .chat
            .papers
            .iter()
            .filter_map(source)
            .map(|s| (s.paper.id, s.pages))
            .collect();
        let given: Vec<Source> = given.iter().filter_map(source).collect();
        let new: Vec<Source> = new.iter().filter_map(source).collect();
        let mut q = Question {
            session: a.chat.session.clone(),
            model: model.id,
            web: self.store.settings.assistant.web_search,
            text: question.text.clone(),
            pictures: question.pictures.clone(),
            pictures_before: said.iter().flat_map(|m| m.pictures.clone()).collect(),
            ..Default::default()
        };
        let said = said.to_vec();
        let chat = a.chat.id;
        let stop = Arc::new(AtomicBool::new(false));
        let id = a.next_run;
        a.next_run += 1;
        a.error = None;
        let unmade = a.unmade.take_if(|(c, _)| *c == chat);
        a.run = Some(Run {
            id,
            chat,
            papers: a.chat.papers.clone(),
            model: model.name,
            text: String::new(),
            search: None,
            stop: stop.clone(),
        });
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.spawn(
            "ask the assistant",
            move || {
                (q.before, _) = chat::attachments(&given, chat::ROOM);
                let taken = q.before.iter().map(|a| chat::tokens(&a.text)).sum();
                let (new, cut) = chat::attachments(&new, chat::ROOM.saturating_sub(taken));
                q.new = new;
                q.before.extend(chat::transcript(&said));
                q.new.extend(unmade.map(|(_, text)| Attachment {
                    uri: "trellis://changes".into(),
                    text,
                }));
                let mut answer = String::new();
                let mut waiting = String::new();
                let mut last: Option<Instant> = None;
                let flush = |piece: String| {
                    handle.update(move |s: &mut Trellis, _: &mut Tx| {
                        if let Some(r) = s.assistant.run.as_mut().filter(|r| r.id == id) {
                            r.text.push_str(&piece);
                            r.search = None;
                        }
                    });
                };
                let result = tool.ask(&q, &stop, |event| match event {
                    Event::Search(query) => {
                        let query = query.to_string();
                        handle.update(move |s: &mut Trellis, _: &mut Tx| {
                            if let Some(r) = s.assistant.run.as_mut().filter(|r| r.id == id) {
                                r.search = Some(query);
                            }
                        });
                    }
                    Event::Text(t) => {
                        answer.push_str(t);
                        waiting.push_str(t);
                        if last.is_none_or(|at| at.elapsed() >= FLUSH) {
                            last = Some(Instant::now());
                            flush(std::mem::take(&mut waiting));
                        }
                    }
                    Event::Session(session) => {
                        let session = session.to_string();
                        handle.update(move |s: &mut Trellis, _: &mut Tx| {
                            s.update_chat(chat, |c| {
                                c.session = Some(session.clone());
                                c.given.clear();
                            })
                        });
                    }
                    Event::Title(title) => {
                        let title = title.to_string();
                        handle.update(move |s: &mut Trellis, _: &mut Tx| {
                            s.update_chat(chat, |c| c.title = title.clone())
                        });
                    }
                });
                if !waiting.is_empty() {
                    flush(waiting);
                }
                // Changes are made only once the whole answer is there.
                let plan = result.is_ok().then(|| edits::plan(&answer, &pages));
                (result, plan, cut)
            },
            move |s, (result, plan, cut), _| s.answered(id, result, plan, cut),
        );
    }

    fn answered(&mut self, id: u64, result: Result<(), Error>, plan: Option<Plan>, cut: bool) {
        let Some(mut run) = self.assistant.run.take_if(|r| r.id == id) else {
            // Stopped, and saved then.
            return;
        };
        if let Some(plan) = plan {
            let report = self.make_changes(run.chat, &plan);
            run.text = [plan.text, report].join("\n\n");
        }
        let empty = run.text.trim().is_empty();
        let chat = run.chat;
        self.keep_answer(run);
        match result {
            Err(e) => self.assistant.error = Some((chat, e)),
            Ok(()) if empty => {
                let why = t!("the answer was empty").to_string();
                self.assistant.error = Some((chat, Error::Failed(why)))
            }
            Ok(()) => {}
        }
        if cut {
            self.notify(t!(
                "The papers are too long to send whole, so their last pages were left out."
            ));
        }
    }

    /// Makes the changes to papers that an answer asked for, as one step to
    /// undo, and says in Markdown what came of them.
    fn make_changes(&mut self, chat: ChatId, plan: &Plan) -> String {
        let mut report = Vec::new();
        if !plan.highlights.is_empty() || !plan.outlines.is_empty() {
            // A failure has been reported as it happened.
            let Some(done) = self.change(|s| s.carry_out(plan)) else {
                return String::new();
            };
            let name = |id: PaperId| {
                let paper = self.store.lib.paper(id);
                let title = paper.map(|p| chat::title_from(&p.title));
                // As the model links to papers.
                let title = title.unwrap_or_default().replace(['[', ']'], "");
                format!("[{title}]({})", places::reference(id))
            };
            for (id, n) in &done.highlights {
                report.push(tf!(
                    "Highlights added to {title}: {n}",
                    title = name(*id),
                    n = n
                ));
            }
            for id in &done.outlines {
                report.push(tf!("Table of contents made for {title}", title = name(*id)));
            }
            if done.already > 0 {
                report.push(tf!("Highlighted before: {n}", n = done.already));
            }
            for (id, _) in &done.highlights {
                self.show_made(*id, true, false);
            }
            for id in &done.outlines {
                self.show_made(*id, false, true);
            }
        }
        let mut unmade = Vec::new();
        for quote in &plan.missing {
            let quote = chat::title_from(quote);
            unmade.push(tf!("Not found in the PDF: “{quote}”", quote = quote));
        }
        if plan.broken {
            unmade.push(t!("Some of the changes could not be made.").into());
        }
        if !unmade.is_empty() {
            let text = format!(
                "What Trellis could not change for your last answer:\n{}\n",
                unmade.join("\n")
            );
            self.assistant.unmade = Some((chat, text));
        }
        report.extend(unmade);
        report.iter().map(|line| format!("- {line}\n")).collect()
    }

    /// Saves what has arrived of an answer.
    fn keep_answer(&mut self, run: Run) {
        let (text, _) = edits::shown(&run.text);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // It answered, so it has the papers.
        self.update_chat(run.chat, |c| {
            for p in &run.papers {
                if !c.given.contains(p) {
                    c.given.push(*p);
                }
            }
        });
        if let Some(chat) = self.assistant.chats.iter().find(|c| c.id == run.chat) {
            let message = Message {
                mine: false,
                text: text.to_string(),
                model: run.model,
                pictures: Vec::new(),
            };
            self.record(chat.clone(), message);
        }
    }

    /// Ends the answer in progress, keeping what has arrived.
    pub fn stop_answer(&mut self) {
        if let Some(run) = self.assistant.run.take() {
            run.stop.store(true, Ordering::Relaxed);
            self.keep_answer(run);
        }
    }

    fn drop_run(&mut self) {
        if let Some(run) = self.assistant.run.take() {
            run.stop.store(true, Ordering::Relaxed);
        }
    }
}

// Menus

/// The id of a menu's title. A menu with an empty id in it is not shown.
const HEADING: &str = "heading";

fn model_menu(s: &Trellis, tx: &mut Tx) {
    let a = &s.assistant;
    let current = a.model(&s.store.settings.assistant.model).map(|m| &m.id);
    let mut menu = PopupMenu::new().item(PopupItem::new(HEADING, "OpenCode Go").enabled(false));
    for m in a.models() {
        menu =
            menu.item(PopupItem::new(m.id.clone(), m.name.clone()).checked(current == Some(&m.id)));
    }
    tx.popup_menu(menu, "assistant-model", |s: &mut Trellis, picked, _| {
        if let Some(id) = picked.filter(|id| *id != HEADING) {
            s.store.settings.assistant.model = id.to_string();
            s.save_settings();
        }
    });
}

fn add_menu(s: &Trellis, tx: &mut Tx) {
    let mut menu = PopupMenu::new()
        .item(PopupItem::new(HEADING, t!("Add to this chat")).enabled(false))
        .separator();
    let papers: Vec<PaperId> = s.papers_at_hand();
    if papers.is_empty() {
        menu = menu.item(
            PopupItem::new("none", t!("Select papers in the library or open a PDF")).enabled(false),
        );
    }
    for id in papers.iter().take(20) {
        if let Some(p) = s.store.lib.paper(*id) {
            menu = menu.item(PopupItem::new(id.to_string(), chat::title_from(&p.title)));
        }
    }
    if papers.len() > 1 {
        menu = menu
            .separator()
            .item(PopupItem::new("all", tf!("All {n}", n = papers.len())));
    }
    tx.popup_menu(
        menu,
        "assistant-add",
        move |s: &mut Trellis, picked, _| match picked {
            Some("all") => s.add_to_chat(&papers),
            Some(id) => {
                if let Ok(id) = PaperId::parse_str(id) {
                    s.add_to_chat(&[id]);
                }
            }
            None => {}
        },
    );
}

// Views

/// The title bar's button, left of the sync button.
pub fn toggle_button(s: &Trellis, look: &Look, right: f32, size: f32) -> El {
    let p = look.p;
    let open = s.assistant.pane.is_open();
    let mut b = el()
        .key("assistant-toggle")
        .role("button")
        .label(t!("Toggle Assistant"))
        .help(t!("Toggle Assistant"))
        .checked(open)
        .focusable(true)
        .pin(None, Some((TITLE_BAR_H - size) / 2.0), Some(right), None)
        .size(size, size)
        .center()
        .radius(size / 2.0)
        .on_press(|s: &mut Trellis, tx: &mut Tx| s.toggle_assistant(tx))
        .child(icon(&icons::SPARKLES, 16.0).color(if open { p.accent } else { p.text_secondary }));
    b = if open {
        b.fill(p.sidebar_item_active)
    } else {
        b.hover(p.hover)
    };
    b
}

/// The panel. `titlebar`: it reaches the window's top, where its header makes
/// room for the title bar's buttons.
pub fn view(s: &Trellis, look: &Look, titlebar: bool) -> El {
    let p = look.p;
    let a = &s.assistant;
    let title = if a.history {
        t!("Chats").to_string()
    } else if a.chat.title.is_empty() {
        t!("New Chat").to_string()
    } else {
        a.chat.title.clone()
    };
    let header = row()
        .key("assistant-header")
        .w_full()
        .h(TITLE_BAR_H)
        .pl(16.0)
        .pr(if titlebar {
            crate::sync::button_room(look)
        } else {
            8.0
        })
        .gap(2.0)
        .items_center()
        .window_drag()
        .child(
            text(title)
                .font(look.ty(13.0, 600.0))
                .color(p.text)
                .truncate()
                .shrink(),
        )
        .child(spacer())
        .child(icon_button(
            look,
            "assistant-history",
            &icons::HISTORY,
            t!("Chats"),
            |s, _| s.assistant.history = !s.assistant.history,
        ))
        .child(icon_button(
            look,
            "assistant-new",
            &icons::SQUARE_PEN,
            t!("New Chat"),
            |s, tx| {
                s.new_chat();
                tx.focus(DRAFT, false);
            },
        ));
    let mut panel = col()
        .key("assistant")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.inspector)
        .child(header);
    panel = if a.history {
        panel.child(history(s, look))
    } else if let (Status::Failed(e), true) = (&a.status, a.messages.is_empty()) {
        panel.child(welcome(look, e))
    } else {
        panel
            .child(conversation(s, look))
            .child(composer(s, look))
            .on_payload_drop_as(|s: &mut Trellis, d: &PaperDrag, _, _: &mut Tx| {
                s.drop_target = None;
                s.add_to_chat(&d.papers);
            })
    };
    // A line between it and what is on its left.
    panel.child(
        el().pin(Some(0.0), Some(0.0), None, Some(0.0))
            .w(1.0)
            .fill(p.separator)
            .a11y_hidden(),
    )
}

fn scroller(key: &str, stick: bool) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(if stick {
            ScrollSpec::stick_bottom()
        } else {
            ScrollSpec::default()
        })
}

/// While OpenCode can't be asked: what it takes.
fn welcome(look: &Look, e: &Error) -> El {
    let p = look.p;
    scroller("assistant-welcome", false).child(
        col()
            .w_full()
            .px(24.0)
            .pt(48.0)
            .gap(12.0)
            .items_center()
            .child(icon(&icons::SPARKLES, 28.0).color(p.accent))
            .child(
                text(t!("Ask about your papers"))
                    .font(look.ty(15.0, 600.0))
                    .color(p.text),
            )
            .child(
                text(t!(
                    "The assistant answers with your OpenCode Go subscription, through the opencode tool on this computer."
                ))
                .font(look.ty(12.0, 400.0))
                .color(p.text_secondary)
                .wrap()
                .w_full(),
            )
            .child(
                text(explain(e))
                    .font(look.ty(12.0, 400.0))
                    .color(p.text)
                    .wrap()
                    .w_full(),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(button(
                        look,
                        "assistant-settings",
                        t!("Settings…"),
                        false,
                        |s, tx| {
                            s.settings.section = crate::settings_window::Section::Ai;
                            s.open_settings(tx);
                        },
                    ))
                    .child(button(
                        look,
                        "assistant-check",
                        t!("Try Again"),
                        true,
                        |s, _| s.check_opencode(),
                    )),
            ),
    )
}

fn history(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let a = &s.assistant;
    let mut list = col().w_full().px(8.0).pb(16.0).gap(2.0);
    if a.chats.is_empty() {
        list = list.child(
            text(t!("No chats yet"))
                .font(look.body())
                .color(p.text_tertiary)
                .padding(8.0),
        );
    }
    for c in &a.chats {
        let id = c.id;
        let when = chrono::DateTime::from_timestamp(c.updated, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let current = a.chat.id == id;
        let mut item = row()
            .key(format!("chat-{id}"))
            .role("button")
            .label(c.title.clone())
            .focusable(true)
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .radius(7.0)
            .on_press(move |s: &mut Trellis| s.open_chat(id))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(c.title.clone())
                            .font(look.body())
                            .color(p.text)
                            .truncate()
                            .a11y_hidden(),
                    )
                    .child(text(when).font(look.small()).color(p.text_tertiary)),
            )
            .child(icon_button(
                look,
                &format!("chat-delete-{id}"),
                &icons::TRASH,
                t!("Delete Chat"),
                move |s, _| s.confirm_delete_chat(id),
            ));
        item = if current {
            item.fill(p.sidebar_item_active)
        } else {
            item.hover(p.hover)
        };
        list = list.child(item);
    }
    scroller("assistant-chats", false).child(list)
}

fn conversation(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let a = &s.assistant;
    let run = a.running_here();
    let mut list = col()
        .w_full()
        .px(MARGIN)
        .pt(8.0)
        .pb(16.0)
        .gap(16.0)
        .key(format!("messages-{}", a.chat.id));
    if a.messages.is_empty() {
        list = list.child(
            text(t!(
                "Add a paper below, or drag one here from the library, then ask about it."
            ))
            .font(look.body())
            .color(p.text_tertiary)
            .wrap()
            .w_full(),
        );
    }
    let sources = a.sources();
    for (i, m) in a.messages.iter().enumerate() {
        list = list.child(if m.mine {
            question(a, look, i, m)
        } else {
            answer(a, look, i, &a.linked(&m.text, &sources), Some(m))
        });
    }
    if let Some(r) = run {
        let (body, changes) = edits::shown(&r.text);
        let doing = if let Some(query) = &r.search {
            Some(tf!("Searching the web: {query}", query = query))
        } else if changes {
            Some(t!("Marking the PDF…").to_string())
        } else {
            body.is_empty().then(|| t!("Thinking…").to_string())
        };
        if !body.is_empty() {
            list = list.child(answer(a, look, a.messages.len(), &body, None));
        }
        if let Some(doing) = doing {
            list = list.child(
                text(doing)
                    .key("assistant-thinking")
                    .font(look.body())
                    .color(p.text_tertiary)
                    .wrap()
                    .w_full(),
            );
        }
    } else if a.messages.last().is_some_and(|m| m.mine) || a.error_here().is_some() {
        // The question has no answer, or only part of one.
        let why = match (&a.status, a.error_here()) {
            (Status::Failed(e), _) | (_, Some(e)) => Some(explain(e)),
            _ => None,
        };
        let mut c = col().key("assistant-error").w_full().gap(8.0);
        if let Some(why) = why {
            c = c.child(
                text(why)
                    .font(look.ty(12.0, 400.0))
                    .color(p.danger)
                    .wrap()
                    .w_full()
                    .selectable(true),
            );
        }
        if a.run.is_none() && a.messages.last().is_some_and(|m| m.mine) {
            c = c.child(row().child(button(
                look,
                "assistant-retry",
                t!("Try Again"),
                false,
                |s, _| match s.assistant.status {
                    Status::Ready(_) => s.ask(),
                    _ => s.check_opencode(),
                },
            )));
        }
        list = list.child(c);
    }
    scroller(SCROLL, true).child(list)
}

fn question(a: &AssistantState, look: &Look, i: usize, m: &Message) -> El {
    let p = look.p;
    let mut c = col().w_full().pl(32.0).gap(6.0).items_end();
    if !m.pictures.is_empty() {
        let pictures = m.pictures.iter().map(|picture| {
            let (w, h) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
            // Small ones at their own size on a screen with two pixels to
            // the point.
            let scale = (PICTURE / w.max(h)).min(0.5);
            self::picture(a, look, picture)
                .size((w * scale).max(8.0), (h * scale).max(8.0))
                .radius(8.0)
        });
        c = c.child(
            row()
                .w_full()
                .flex_wrap()
                .justify_end()
                .gap(6.0)
                .children(pictures),
        );
    }
    if !m.text.is_empty() {
        c = c.child(
            text(m.text.clone())
                .key(format!("message-{i}"))
                .font(look.body())
                .color(p.text)
                .wrap()
                .selectable(true)
                .max_w_full()
                .px(12.0)
                .py(8.0)
                .radius(12.0)
                .fill(p.chip),
        );
    }
    c
}

/// A picture of the user's, or the space it takes until it is decoded.
fn picture(a: &AssistantState, look: &Look, picture: &Picture) -> El {
    let e = el()
        .role("image")
        .label(t!("Picture"))
        .border(1.0, look.p.separator);
    match a.drawn(picture) {
        Some(pixels) => e.pixels_fit(pixels, SurfaceFit::Fill),
        None => e.fill(look.p.chip),
    }
}

/// The pictures in the question being written, each with a button to take it
/// out again.
fn thumbnails(a: &AssistantState, look: &Look) -> El {
    let p = look.p;
    let pictures = a.pictures.iter().enumerate().map(|(i, one)| {
        picture(a, look, one)
            .key(format!("picture-{i}"))
            .size(THUMBNAIL, THUMBNAIL)
            .radius(8.0)
            .child(
                el().key(format!("picture-remove-{i}"))
                    .role("button")
                    .label(t!("Remove"))
                    .help(t!("Remove"))
                    .focusable(true)
                    .pin(None, Some(3.0), Some(3.0), None)
                    .size(18.0, 18.0)
                    .center()
                    .radius(9.0)
                    .fill(p.window)
                    .border(1.0, p.separator)
                    .on_press(move |s: &mut Trellis| {
                        if i < s.assistant.pictures.len() {
                            s.assistant.pictures.remove(i);
                        }
                    })
                    .child(icon(&icons::X, 10.0).color(p.text_secondary)),
            )
    });
    let waiting = (a.pasting > 0).then(|| {
        el().key("picture-waiting")
            .size(THUMBNAIL, THUMBNAIL)
            .radius(8.0)
            .fill(p.chip)
    });
    row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .children(pictures.chain(waiting))
}

/// An answer as Markdown, and the message it is once it has all arrived.
fn answer(a: &AssistantState, look: &Look, i: usize, body: &str, message: Option<&Message>) -> El {
    let p = look.p;
    // Formulas wider than this scroll sideways.
    let style = rune_kit::MarkdownStyle::from_kit(&look.kit)
        .text_width((a.pane.width() - 2.0 * MARGIN).max(0.0));
    let markdown = rune_kit::Markdown::new(body.to_string())
        .key(format!("message-{i}"))
        .selectable(true)
        .streaming(message.is_none())
        .streaming_motion(false)
        .wrap_anywhere(true)
        .on_link_tx(|s: &mut Trellis, url: &str, tx: &mut Tx| {
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = tx.open_url(url);
            } else if let Some((paper, place)) = places::read_link(url) {
                s.open_place(paper, place);
            }
        })
        .style(style)
        .build(&look.kit);
    let mut c = col().w_full().gap(4.0).child(markdown);
    if let Some(m) = message {
        let copied = places::unlinked(&m.text);
        c = c.child(
            row()
                .w_full()
                .gap(4.0)
                .items_center()
                .child(
                    text(m.model.clone())
                        .font(look.small())
                        .color(p.text_tertiary),
                )
                .child(icon_button(
                    look,
                    &format!("copy-{i}"),
                    &icons::COPY,
                    t!("Copy"),
                    move |s, tx| {
                        tx.copy(copied.clone());
                        s.notify(t!("Copied"));
                    },
                )),
        );
    }
    c
}

/// A paper in the chat: its title, and how its text is doing.
fn paper_chip(s: &Trellis, look: &Look, id: PaperId) -> Option<El> {
    let p = look.p;
    let paper = s.store.lib.paper(id)?;
    let mut ink = p.text_tertiary;
    let (detail, help) = match s.assistant.texts.get(&id).map(|t| &t.state) {
        None | Some(TextState::Reading) => (t!("Reading…").to_string(), String::new()),
        Some(TextState::Ready { tokens: 0, .. }) => {
            ink = p.danger;
            (
                t!("details only").to_string(),
                t!("No text could be read from a PDF of this paper. Only its details and abstract are sent.")
                    .to_string(),
            )
        }
        Some(TextState::Ready { pages, tokens, .. }) => (
            tf!("{n} pages", n = pages.len()),
            tf!("About {n} tokens", n = tokens),
        ),
        Some(TextState::Failed(e)) => {
            ink = p.danger;
            (t!("details only").to_string(), e.clone())
        }
    };
    let help = if help.is_empty() {
        paper.title.clone()
    } else {
        format!("{}\n{help}", paper.title)
    };
    let given = s.assistant.chat.given.contains(&id);
    let mut chip = row()
        .key(format!("chat-paper-{id}"))
        .help(help)
        .h(look.px(24.0))
        .max_w(260.0)
        .shrink()
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(p.chip)
        .child(icon(&icons::FILE_TEXT, 12.0).color(p.text_secondary))
        .child(
            text(paper.title.clone())
                .font(look.ty(12.0, 400.0))
                .color(p.text)
                .truncate()
                .shrink(),
        )
        .child(text(detail).font(look.small()).color(ink));
    // What the model was given it can't be made to forget.
    if !given {
        chip = chip.child(
            el().key(format!("chat-paper-remove-{id}"))
                .role("button")
                .label(tf!("Remove {name}", name = paper.title))
                .size(14.0, 14.0)
                .center()
                .radius(7.0)
                .hover(p.hover)
                .on_press(move |s: &mut Trellis| s.remove_from_chat(id))
                .child(icon(&icons::X, 10.0).color(p.text_secondary)),
        );
    }
    Some(chip)
}

/// Whether the model may search the web, for the questions from here on.
fn web_button(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let on = s.store.settings.assistant.web_search;
    let mut b = el()
        .key("assistant-web")
        .role("switch")
        .label(t!("Search the web"))
        .help(t!("Search the web"))
        .checked(on)
        .focusable(true)
        .size(look.px(26.0), look.px(26.0))
        .center()
        .radius(13.0)
        .on_press(|s: &mut Trellis| {
            let web = &mut s.store.settings.assistant.web_search;
            *web = !*web;
            s.save_settings();
        })
        .child(icon(&icons::GLOBE, 15.0).color(if on { p.accent } else { p.text_secondary }));
    b = if on {
        b.fill(p.sidebar_item_active)
    } else {
        b.hover(p.hover)
    };
    b
}

fn composer(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let a = &s.assistant;
    let mut papers = row().w_full().flex_wrap().gap(4.0).children(
        a.chat
            .papers
            .iter()
            .filter_map(|id| paper_chip(s, look, *id)),
    );
    // The paper in front of the user is one click away.
    let offered = s
        .papers_at_hand()
        .first()
        .copied()
        .and_then(|id| s.store.lib.paper(id));
    if let Some(paper) = offered {
        let id = paper.id;
        papers = papers.child(
            row()
                .key("assistant-offer")
                .role("button")
                .label(tf!("Add {name}", name = paper.title))
                .help(tf!("Add {name}", name = paper.title))
                .focusable(true)
                .h(look.px(24.0))
                .max_w(260.0)
                .shrink()
                .px(8.0)
                .gap(6.0)
                .items_center()
                .radius(6.0)
                .border(1.0, p.separator)
                .hover(p.hover)
                .on_press(move |s: &mut Trellis| s.add_to_chat(&[id]))
                .child(icon(&icons::PLUS, 12.0).color(p.accent_text))
                .child(
                    text(paper.title.clone())
                        .font(look.ty(12.0, 400.0))
                        .color(p.text_secondary)
                        .truncate()
                        .shrink()
                        .a11y_hidden(),
                ),
        );
    }
    let draft = text_input(&a.draft, look.body())
        .key(DRAFT)
        .label(t!("Ask about your papers"))
        .placeholder(t!("Ask about your papers"), p.text_tertiary)
        .wrap()
        .color(p.text)
        .w_full()
        .min_h(look.px(40.0))
        .max_h(look.px(160.0))
        .on_edit(|s: &mut Trellis| &mut s.assistant.draft)
        .on_input_paste(|s: &mut Trellis, pasted, _| s.paste_pictures(pasted))
        .on_submit(|s: &mut Trellis, tx: &mut Tx| s.send(tx));
    let model = a
        .model(&s.store.settings.assistant.model)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| match a.status {
            Status::Failed(_) => t!("Not connected").to_string(),
            _ => t!("Connecting…").to_string(),
        });
    let running = a.run.is_some();
    let ready = running || s.can_send();
    let send = el()
        .key("assistant-send")
        .role("button")
        .label(if running { t!("Stop") } else { t!("Send") })
        .help(if running { t!("Stop") } else { t!("Send") })
        .focusable(true)
        .size(look.px(26.0), look.px(26.0))
        .center()
        .radius(look.px(13.0))
        .fill(if ready { p.accent } else { p.chip })
        .on_press(|s: &mut Trellis, tx: &mut Tx| {
            if s.assistant.run.is_some() {
                s.stop_answer();
            } else {
                s.send(tx);
            }
        })
        .child(
            icon(
                if running {
                    &icons::SQUARE
                } else {
                    &icons::ARROW_UP
                },
                if running { 11.0 } else { 15.0 },
            )
            .color(if ready { Color::WHITE } else { p.text_tertiary }),
        );
    let tools = row()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(icon_button(
            look,
            "assistant-add",
            &icons::PAPERCLIP,
            t!("Add papers"),
            |s, tx| add_menu(s, tx),
        ))
        .child(web_button(s, look))
        .child(
            row()
                .key("assistant-model")
                .role("button")
                .label(model.clone())
                .help(t!("Model"))
                .focusable(true)
                .h(look.px(26.0))
                .px(8.0)
                .gap(4.0)
                .shrink()
                .items_center()
                .radius(7.0)
                .hover(p.hover)
                .on_press(|s: &mut Trellis, tx: &mut Tx| model_menu(s, tx))
                .child(
                    text(model)
                        .font(look.ty(12.0, 400.0))
                        .color(p.text_secondary)
                        .truncate()
                        .shrink()
                        .a11y_hidden(),
                )
                .child(icon(&icons::CHEVRON_DOWN, 12.0).color(p.text_tertiary)),
        )
        .child(spacer())
        .child(send);
    let mut c = col()
        .key("assistant-composer")
        .w_full()
        .px(12.0)
        .pb(12.0)
        .gap(8.0);
    if offered.is_some() || !a.chat.papers.is_empty() {
        c = c.child(papers);
    }
    let mut input = col()
        .w_full()
        .gap(4.0)
        .padding(8.0)
        .radius(10.0)
        .fill(p.window)
        .border(1.0, p.separator);
    if !a.pictures.is_empty() || a.pasting > 0 {
        input = input.child(thumbnails(a, look));
    }
    c.child(input.child(draft).child(tools))
}

impl AssistantState {
    /// Why the chat shown has no answer.
    fn error_here(&self) -> Option<&Error> {
        self.error
            .as_ref()
            .filter(|(chat, _)| *chat == self.chat.id)
            .map(|(_, e)| e)
    }
}
