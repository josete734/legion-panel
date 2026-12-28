//! A second, lossless presentation of a pending file operation. Never use
//! a rendered name (including an escaped one) as input to a file operation.
use super::{Request, Tasks};
use crate::{
    canvas::{Face, exact_label, measure},
    files::Operation,
};

const ROWS: usize = 13;

/// Stay inside the narrowest 8-unit portrait card with both thumb columns
/// visible. Using a fixed line budget preserves position across rotation.
fn lines(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    for paragraph in text.split('\n') {
        let mut start = 0;
        for (i, c) in paragraph.char_indices() {
            if i > start && measure(Face::Medium, 24., &paragraph[start..i + c.len_utf8()]) > 412. {
                result.push(paragraph[start..i].to_owned());
                start = i;
            }
        }
        result.push(paragraph[start..].to_owned());
    }
    result
}

fn needs_review(text: &str) -> bool {
    exact_label(text) != text
        || text.contains("  ")
        || text.contains('…')
        || measure(Face::Semi, 31., text) > 370.
}

fn name(text: &str) -> String {
    let label = exact_label(text);
    if label.contains("  ") {
        label.replace(' ', "<U+0020>")
    } else {
        label
    }
}

/// Only one item is expanded at a time, even in a 20,000-item batch.
pub struct Review {
    destination: String,
    item: usize,
    total: usize,
    page: usize,
    lines: Vec<String>,
    pub active: bool,
    pub required: bool,
}

impl Review {
    fn new(request: &Request, destination: &str) -> Option<Self> {
        let total = match request {
            Request::Rehearse | Request::Close(_) => return None,
            Request::Change(Operation::Undo(undo)) => undo.count(),
            Request::Change(op) => op.steps().len(),
            _ => 1,
        };
        let (_, label, detail, _) = request.detail(destination);
        let mut review = Self {
            destination: destination.into(),
            item: 0,
            total,
            page: 0,
            lines: vec![],
            active: false,
            required: total > 1 || needs_review(&label),
        };
        let (origin, _, note) = review.fields(request);
        review.required |= needs_review(&origin)
            || matches!(request, Request::Change(_)) && needs_review(destination)
            || matches!(
                request,
                Request::Change(
                    Operation::Rename(..)
                        | Operation::Undo(_)
                        | Operation::Duplicate(..)
                        | Operation::Extract(..)
                )
            ) && (needs_review(&note) || needs_review(&detail));
        Some(review)
    }

    fn fields(&self, request: &Request) -> (String, String, String) {
        let destination = &self.destination;
        let (_, mut label, mut note, _) = request.detail(destination);
        let folder = match request {
            Request::Open(item, _) | Request::OpenWith(item) => item.source_folder(),
            Request::Change(op) => match &op.steps()[self.item.min(op.steps().len() - 1)] {
                Operation::Undo(undo) => {
                    let (item, target) = undo.review_step(self.item);
                    label = item.label();
                    note = target;
                    item.source_folder()
                }
                Operation::Copy(item) | Operation::Move(item) => {
                    label = item.label();
                    note = format!("Destino · {destination}");
                    item.source_folder()
                }
                Operation::Trash(item)
                | Operation::Rename(item, _)
                | Operation::Duplicate(item, _)
                | Operation::Extract(item, _) => {
                    label = item.label();
                    item.source_folder()
                }
                Operation::CreateText(_) | Operation::CreateFolder(_) => destination.clone(),
                Operation::Batch(_) => unreachable!("a step is a single operation"),
            },
            _ => String::new(),
        };
        (folder, label, note)
    }

    fn load(&mut self, request: &Request) {
        let (origin, label, note) = self.fields(request);
        self.lines = lines(&format!(
            "Nombre · {}\nCarpeta · {}\n{}",
            name(&label),
            name(&origin),
            name(&note)
        ));
        self.page = 0;
    }

    pub fn visible(&self) -> &[String] {
        let start = self.page * ROWS;
        &self.lines[start..self.lines.len().min(start + ROWS)]
    }

    pub fn title(&self) -> String {
        let mut title = if self.total > 1 {
            format!("Elemento {} de {}", self.item + 1, self.total)
        } else {
            "Nombre y ruta".to_owned()
        };
        if self.lines.len() > ROWS {
            title.push_str(&format!(
                " · {}/{}",
                self.page + 1,
                self.lines.len().div_ceil(ROWS)
            ));
        }
        title
    }

    pub fn action(&self) -> String {
        if self.more_text() {
            "Seguir leyendo".into()
        } else if self.total > 1 {
            format!("Todo el lote · {}", self.total)
        } else {
            "Revisado".into()
        }
    }

    fn more_text(&self) -> bool {
        (self.page + 1) * ROWS < self.lines.len()
    }

    pub fn can_step(&self, forward: bool) -> bool {
        if forward {
            self.more_text() || self.item + 1 < self.total
        } else {
            self.page != 0 || self.item != 0
        }
    }

    fn step(&mut self, request: &Request, forward: bool) {
        if !self.can_step(forward) {
            return;
        }
        if forward && self.more_text() {
            self.page += 1;
        } else if !forward && self.page > 0 {
            self.page -= 1;
        } else {
            self.item = if forward {
                self.item + 1
            } else {
                self.item - 1
            };
            self.load(request);
            if !forward {
                self.page = (self.lines.len() - 1) / ROWS;
            }
        }
    }
}

impl Tasks {
    pub fn prepare(&mut self, request: Request, destination: &str) {
        self.review = Review::new(&request, destination);
        self.request = Some(request);
    }

    pub fn reviewing(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.active)
    }

    pub fn begin_review(&mut self) {
        if let (Some(review), Some(request)) = (&mut self.review, &self.request) {
            review.active = true;
            review.item = 0;
            review.load(request);
        }
    }

    pub fn step_review(&mut self, forward: bool) {
        if let (Some(r), Some(request)) = (&mut self.review, &self.request)
            && r.active
        {
            r.step(request, forward);
        }
    }

    /// True consumes this press. Reading the last line never confirms an
    /// operation, even if the user was already holding the affirmative button.
    pub fn intercept_confirmation(&mut self) -> bool {
        let Some(review) = &mut self.review else {
            return false;
        };
        if review.active {
            if review.more_text() {
                review.page += 1;
            } else {
                review.required = false;
                review.active = false;
            }
        } else if review.required {
            self.begin_review();
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_review_walks_captured_names_and_returns_to_the_first() {
        use crate::files::{Browser, Listing};
        let mut b = Browser::default();
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        let changes = (0..b.count())
            .map(|i| Operation::Copy(b.item(i).unwrap()))
            .collect();
        let mut task = Tasks::default();
        task.prepare(
            Request::Change(Operation::batch(changes).unwrap()),
            "Descargas",
        );
        assert!(task.intercept_confirmation());
        for i in 0..b.count() {
            let r = task.review.as_ref().unwrap();
            let shown = r.visible().join("");
            assert!(shown.contains(&b.at(i).unwrap().label()) && shown.contains("Documentos"));
            assert!(shown.contains("Descargas"));
            assert_eq!(r.can_step(true), i + 1 != b.count());
            task.step_review(true);
        }
        for _ in 0..b.count() {
            task.step_review(false);
        }
        assert_eq!(task.review.as_ref().unwrap().item, 0);
        task.close();
        assert!(!task.reviewing());
    }

    #[test]
    fn review_preserves_the_middle_and_does_not_execute_on_the_last_page() {
        let mut task = Tasks::default();
        let value = format!("{}海  📷{}.txt", "foo".repeat(34), "A".repeat(120));
        task.prepare(
            Request::Change(Operation::CreateText(value.clone())),
            "Pruebas",
        );
        assert!(task.intercept_confirmation() && task.reviewing());
        let mut seen = String::new();
        while task.reviewing() {
            let r = task.review.as_ref().unwrap();
            for line in r.visible() {
                assert!(measure(Face::Medium, 24., line) <= 412.);
                seen.push_str(line);
            }
            assert!(task.intercept_confirmation());
        }
        assert!(seen.contains(&name(&value)));
        assert!(seen.contains("<U+6D77><U+0020><U+0020><U+1F4F7>"));
        assert!(!task.intercept_confirmation());
        assert!(
            matches!(task.request.as_ref(), Some(Request::Change(Operation::CreateText(n))) if n == &value)
        );
        task.close();
        assert!(task.review.is_none());
    }
}
