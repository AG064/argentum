// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a model takes in, as small icons and in words. What nobody says is not guessed.

use argentum_domain::model_inputs::ModelInput;

use crate::settings::Book;

/// How it is shown beside the name of a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Takes {
    /// One for each kind, in the order of the kinds.
    pub icons: Vec<&'static str>,
    /// It is not known whether it takes more than text.
    pub unsure: bool,
    /// The same in a sentence.
    pub words: String,
}

impl Takes {
    /// Every model takes text, so one that nothing is known about does too.
    pub fn of(inputs: Option<&[ModelInput]>) -> Self {
        let known = inputs.unwrap_or(&[ModelInput::Text]);
        Self {
            icons: known.iter().map(|one| icon(*one)).collect(),
            unsure: inputs.is_none(),
            words: in_words(inputs),
        }
    }

    /// The same with what the owner says about the model.
    pub fn by(book: &Book, model: &str, inputs: Option<&[ModelInput]>) -> Self {
        let known = inputs.unwrap_or(&[ModelInput::Text]);
        if known.contains(&ModelInput::Image) || !book.is_said_to_see(model) {
            return Self::of(inputs);
        }
        let mut known = known.to_vec();
        known.push(ModelInput::Image);
        known.sort_unstable();
        Self::of(Some(&known))
    }

    /// How many icons it has, with the sign for what is not known.
    pub fn places(&self) -> usize {
        self.icons.len() + usize::from(self.unsure)
    }

    /// The same when all that is known is whether it reads pictures.
    pub fn pictures(reads: Option<bool>) -> Self {
        Self::of(with_pictures(reads).as_deref())
    }
}

const fn icon(input: ModelInput) -> &'static str {
    match input {
        ModelInput::Text => "type",
        ModelInput::Image => "image",
        ModelInput::Audio => "audio-lines",
        ModelInput::Video => "video",
        ModelInput::File => "file",
    }
}

fn word(input: ModelInput) -> &'static str {
    match input {
        ModelInput::Text => tr!("text"),
        ModelInput::Image => tr!("pictures"),
        ModelInput::Audio => tr!("audio"),
        ModelInput::Video => tr!("video"),
        ModelInput::File => tr!("files"),
    }
}

/// "text, pictures", in the language of the app.
pub fn list(inputs: &[ModelInput]) -> String {
    let words: Vec<_> = inputs.iter().map(|one| word(*one)).collect();
    words.join(", ")
}

/// The same in a sentence.
pub fn in_words(inputs: Option<&[ModelInput]>) -> String {
    match inputs {
        Some(inputs) => tr!("Takes {list}", list = list(inputs)),
        None => tr!("Takes text. Whether it takes pictures is not known.").to_owned(),
    }
}

/// What a model takes in when all that is known is whether it reads pictures.
pub fn with_pictures(reads: Option<bool>) -> Option<Vec<ModelInput>> {
    reads.map(|reads| {
        let mut inputs = vec![ModelInput::Text];
        inputs.extend(reads.then_some(ModelInput::Image));
        inputs
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_knows_best() {
        use ModelInput::{File, Image, Text};
        let mut book = Book::default();
        let list = crate::settings::Value::is("small, big");
        book.load("models.images", list).expect("a list");
        for (inputs, icons) in [
            (None, vec!["type", "image"]),
            (Some(&[Text, File][..]), vec!["type", "image", "file"]),
            (Some(&[Text, Image][..]), vec!["type", "image"]),
        ] {
            let takes = Takes::by(&book, "big", inputs);
            assert_eq!((takes.icons, takes.unsure), (icons, false));
        }
        assert!(Takes::by(&book, "other", None).unsure);
    }

    #[test]
    fn what_is_not_known_is_said_and_not_guessed() {
        let both = Takes::pictures(Some(true));
        assert_eq!(both.icons, ["type", "image"]);
        assert_eq!(both.words, "Takes text, pictures");
        assert!(!both.unsure);

        let text = Takes::pictures(Some(false));
        assert_eq!((text.words.as_str(), text.unsure), ("Takes text", false));

        let open = Takes::pictures(None);
        assert_eq!(open.icons, text.icons);
        assert!(open.unsure && open.words.contains("not known"));
        assert_eq!([both.places(), text.places(), open.places()], [2, 1, 2]);
    }
}
