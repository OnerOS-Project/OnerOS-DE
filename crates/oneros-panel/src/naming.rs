//! The question for another name of an icon on the desktop.

use std::path::{Path, PathBuf};

use oneros_draw::{Fonts, Painter, Pixmap};
use oneros_ui::look::Look;
use oneros_ui::parts::{Answer, Question};
use oneros_ui::{Editing, Fields, Held, Key, Text};
use oneros_x11::Backdrop;

use crate::menu::Action;

pub const RADIUS: f32 = 14.0;
const SIZE: (f32, f32) = (420.0, 200.0);

pub struct Naming {
    painter: Painter,
    scale: f32,
    question: Question<PathBuf>,
    editing: Editing,
}

impl Fields for Naming {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        SIZE
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        self.question.field_at(at, SIZE)
    }

    fn field(&mut self) -> Option<&mut Text> {
        self.question.text.as_mut()
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl Naming {
    /// `None` for a name that is not in UTF-8, as typing would change it.
    pub fn new(scale: f32, path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_owned();
        let size = |logical: f32| (logical * scale).round() as u32;
        let title = "Zmień nazwę".to_owned();
        let question = Question::new(title, name.clone(), "Zmień", path.to_owned());
        Some(Self {
            painter: Painter::new(scale, (size(SIZE.0), size(SIZE.1)))?,
            scale,
            question: question.with_name(name, path.is_dir()).alone(),
            editing: Editing::default(),
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn path(&self) -> &Path {
        &self.question.subject
    }

    pub fn name(&self) -> &str {
        let text = self.question.text.as_ref();
        text.map_or("", |text| text.as_str().trim())
    }

    /// Say why the name is not accepted.
    pub fn refuse(&mut self, problem: String) {
        self.question.problem = Some(problem);
    }

    fn place(&self, x: i16, y: i16) -> (f32, f32) {
        (f32::from(x) / self.scale, f32::from(y) / self.scale)
    }

    fn answered(answer: Answer) -> Action {
        match answer {
            Answer::Yes => Action::Rename,
            Answer::No => Action::Close,
            Answer::Open => Action::Redraw,
        }
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        self.question.point(self.place(x, y), SIZE)
    }

    pub fn click(&mut self, x: i16, y: i16) -> Action {
        let at = self.place(x, y);
        Self::answered(self.question.press(at, SIZE, (false, false)))
    }

    pub fn release(&mut self) {
        self.question.release();
    }

    pub fn key(&mut self, key: Key, held: Held) -> Action {
        Self::answered(self.question.key(key, held))
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, SIZE, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        self.painter.clear(0.0, 0.0, SIZE.0, SIZE.1);
        self.question.draw(&mut self.painter, fonts, look, SIZE);
        self.editing.draw(&mut self.painter, fonts, look);
    }
}
