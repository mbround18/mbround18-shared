//! Turning an idea into a storyboard: what the language model is asked, and reading its answer.

use mbr_svggen::{LanguageModel, Message};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

/// Most shots in a storyboard.
pub const MAX_SHOTS: u32 = 24;

const SYSTEM: &str = "You plan short animated films as storyboards. Answer with one JSON object \
    and nothing else: {\"look\": string, \"music\": string, \"shots\": [{\"picture\": string, \"motion\": string, \
    \"line\": string}]}. \
    The painter and the animator see one shot at a time and remember nothing, so: \
    \"look\" is under 30 words and is added to every picture. It is only the art style, the \
    colours and the mood; it never mentions a character, a place or a thing. \
    \"picture\" is under 80 words and describes the first frame of the shot: the framing, the \
    place, the light, and only who is visible. Describe each visible character in full every \
    time, with exactly the same words in every shot (species, size, colours, clothing), because \
    a name alone means nothing to the painter. Don't mention anyone who is out of sight, what \
    happened before, or words on screen. \
    \"motion\" is under 30 words: one simple movement that fits in a few seconds, and what \
    the camera does. Call whoever moves by their looks (\"the tiny orange kobold in a blue \
    scarf\"), never by name or \"he\". Everyone stays in view: nobody walks out of the picture or \
    into it, and the camera moves only a little. Vary the framing between wide, medium and close. \
    \"line\" is what a storyteller says over the shot: one plain sentence of 5 to 10 words that \
    moves the story on instead of describing the picture. Names and \"he\" or \"she\" are fine \
    here, and read one after another the lines make a complete little story. \
    \"music\" is under 20 words: the instruments, tempo and mood of one instrumental piece for \
    the whole film. The shots together tell the story from beginning to end.";

/// A planned film.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Board {
    /// Added to every picture, so the shots match.
    pub look: String,
    /// Instruments, tempo and mood.
    #[serde(default)]
    pub music: String,
    /// In order.
    pub shots: Vec<Shot>,
}

/// One shot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shot {
    /// The first frame.
    pub picture: String,
    /// What moves.
    pub motion: String,
    /// What the narrator says.
    #[serde(default)]
    pub line: String,
}

/// Reads the model's answer, which may be wrapped in a code fence or a sentence.
fn parse(answer: &str, shots: u32) -> Option<Board> {
    let json = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
    let mut board: Board = serde_json::from_str(json).ok()?;
    let tidy = |s: &mut String| *s = s.trim().chars().take(1500).collect();
    tidy(&mut board.look);
    tidy(&mut board.music);
    for shot in &mut board.shots {
        tidy(&mut shot.picture);
        tidy(&mut shot.motion);
        tidy(&mut shot.line);
    }
    board.shots.retain(|s| !s.picture.is_empty());
    board.shots.truncate(shots as usize);
    (!board.shots.is_empty()).then_some(board)
}

/// Plans `idea` in `shots` shots. An answer that can't be read is asked for once more.
pub(crate) async fn plan(
    model: &dyn LanguageModel,
    idea: &str,
    shots: u32,
    cancel: CancellationToken,
) -> mbr_svggen::Result<Option<Board>> {
    let mut messages = vec![
        Message::system(SYSTEM),
        Message::user(format!(
            "Plan exactly {shots} shots for this idea:\n\n{idea}"
        )),
    ];
    let first = model.complete(messages.clone(), cancel.clone()).await?;
    if let Some(board) = parse(&first, shots) {
        return Ok(Some(board));
    }
    messages.push(Message::assistant(first));
    messages.push(Message::user(
        "That wasn't the JSON object described. Answer again with only that object.",
    ));
    let second = model.complete(messages, cancel).await?;
    Ok(parse(&second, shots))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_through_fences_and_extra_fields() {
        let answer = "Here you go:\n```json\n{\"title\":\"x\",\"look\":\" ink \",\"shots\":[\
            {\"picture\":\" a door \",\"motion\":\"it opens\",\"line\":\" Knock. \"},{\"picture\":\" \",\"motion\":\"\"},\
            {\"picture\":\"b\",\"motion\":\"\"},{\"picture\":\"c\",\"motion\":\"\"}]}\n```";
        let board = parse(answer, 2).unwrap();
        assert_eq!(board.look, "ink");
        assert_eq!(board.shots.len(), 2);
        assert_eq!(board.shots[0].picture, "a door");
        assert_eq!(board.shots[0].line, "Knock.");
        assert_eq!(
            (board.shots[1].line.as_str(), board.music.as_str()),
            ("", "")
        );
    }

    #[test]
    fn an_answer_without_shots_is_refused() {
        for answer in ["", "}{", "{\"look\":\"x\",\"shots\":[]}", "no"] {
            assert_eq!(parse(answer, 3), None, "{answer}");
        }
    }
}
