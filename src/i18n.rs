//! Language of the texts sent to the person (`hint`, challenge and result `text`).
//!
//! The session state machine writes its instructions in French, the reference
//! language. The server translates them when it sends them, in the language the
//! client asked for in its `hello` (`lang`: `fr` by default, or `en`). A text
//! without a translation is sent as it is; a test checks that there is none.

use std::borrow::Cow;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Fr,
    En,
}

impl Lang {
    /// `en` (or `en-GB`, `en-US`…) gives English; anything else French.
    pub fn parse(s: Option<&str>) -> Lang {
        match s {
            Some(s) if s.to_ascii_lowercase().starts_with("en") => Lang::En,
            _ => Lang::Fr,
        }
    }
}

/// French text → English text, for every fixed text of the state machine.
const EN: &[(&str, &str)] = &[
    // Challenge
    ("Tournez la tête vers la gauche", "Turn your head to the left"),
    ("Tournez la tête vers la droite", "Turn your head to the right"),
    ("Revenez face à l'écran", "Face the screen again"),
    ("Tenez la pose…", "Hold the pose…"),
    ("Regardez à nouveau l'écran", "Look at the screen again"),
    // Framing and frontal captures
    ("Parfait, ne bougez pas…", "Perfect, hold still…"),
    ("Ne bougez pas…", "Hold still…"),
    ("Restez face à la caméra…", "Keep facing the camera…"),
    ("Une seule personne devant la caméra", "Only one person in front of the camera"),
    ("Placez votre visage dans le cadre", "Place your face in the frame"),
    ("On recommence : restez seul, face à l'écran", "Starting again: stay alone, facing the screen"),
    ("Regardez l'écran", "Look at the screen"),
    // Image quality
    ("Approchez-vous", "Move closer"),
    ("Placez votre visage au centre", "Centre your face"),
    ("Restez immobile", "Hold still"),
    ("Trop sombre : éclairez votre visage", "Too dark: light up your face"),
    ("Trop de lumière", "Too much light"),
    ("Tenez la tête droite", "Keep your head straight"),
    // Enrolment circle
    ("Tournez lentement la tête pour remplir le cercle", "Slowly turn your head to fill the circle"),
    ("Encore un peu plus loin…", "A little further…"),
    ("Continuez vers la droite", "Keep going right"),
    ("Continuez en bas à droite", "Keep going down and right"),
    ("Continuez vers le bas", "Keep going down"),
    ("Continuez en bas à gauche", "Keep going down and left"),
    ("Continuez vers la gauche", "Keep going left"),
    ("Continuez en haut à gauche", "Keep going up and left"),
    ("Continuez vers le haut", "Keep going up"),
    ("Continuez en haut à droite", "Keep going up and right"),
    // Results
    ("Temps écoulé. Utilisez votre code PIN ou réessayez.", "Time is up. Use your PIN code or try again."),
    (
        "Le mouvement n'a pas été reconnu. Utilisez votre code PIN ou réessayez.",
        "The movement was not recognised. Use your PIN code or try again.",
    ),
    ("Le visage a changé pendant la vérification. Recommencez.", "The face changed during the check. Start again."),
    ("Visage non reconnu. Utilisez votre code PIN.", "Face not recognised. Use your PIN code."),
    ("Reconnaissance incertaine. Utilisez votre code PIN.", "Uncertain match. Use your PIN code."),
    ("Personne n'est enrôlé sur ce site.", "Nobody is enrolled on this site."),
    (
        "Pas assez de positions capturées. Recommencez, face à la lumière.",
        "Not enough positions captured. Start again, facing the light.",
    ),
    ("Image suspecte (photo ou écran ?). Utilisez votre code PIN.", "Suspicious image (photo or screen?). Use your PIN code."),
    ("Trop d'essais. Utilisez votre code PIN ou réessayez plus tard.", "Too many attempts. Use your PIN code or try again later."),
];

/// The text in `lang`; French texts are the reference.
pub fn localize(lang: Lang, fr: &str) -> Cow<'_, str> {
    match lang {
        Lang::Fr => Cow::Borrowed(fr),
        Lang::En => EN.iter().find(|(f, _)| *f == fr).map_or(Cow::Borrowed(fr), |(_, en)| Cow::Borrowed(*en)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{Dir, RejectReason, issue_hint};

    fn has_en(fr: &str) -> bool {
        EN.iter().any(|(f, _)| *f == fr)
    }

    #[test]
    fn every_text_the_service_sends_has_an_english_version() {
        for d in [Dir::Left, Dir::Right] {
            assert!(has_en(d.text()), "{}", d.text());
        }
        for r in [
            RejectReason::Timeout,
            RejectReason::LivenessFailed,
            RejectReason::Inconsistent,
            RejectReason::NotRecognized,
            RejectReason::Ambiguous,
            RejectReason::EmptyGallery,
            RejectReason::PosesIncomplete,
            RejectReason::SpoofSuspected,
            RejectReason::TooManyAttempts,
        ] {
            assert!(has_en(r.text()), "{}", r.text());
        }
        for issue in ["too_small", "low_confidence", "blurry", "too_dark", "too_bright", "not_frontal", "tilted", "other"] {
            assert!(has_en(issue_hint(&[issue])), "{issue}");
        }
        // The literal hints of the state machine.
        let src = include_str!("live.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        let mut checked = 0;
        for line in code.lines().filter(|l| l.contains("hint = Some(\"") || l.contains("=> \"") && l.contains(".into()")) {
            let text = line.split('"').nth(1).unwrap();
            assert!(has_en(text), "no English for {text:?}");
            checked += 1;
        }
        assert!(checked >= 12, "only {checked} hints found");
        for dir in ["vers la droite", "en bas à droite", "vers le bas", "en bas à gauche", "vers la gauche", "en haut à gauche", "vers le haut", "en haut à droite"] {
            assert!(has_en(&format!("Continuez {dir}")), "{dir}");
        }
    }

    #[test]
    fn the_language_comes_from_the_hello() {
        assert_eq!(Lang::parse(None), Lang::Fr);
        assert_eq!(Lang::parse(Some("fr")), Lang::Fr);
        assert_eq!(Lang::parse(Some("en-GB")), Lang::En);
        assert_eq!(localize(Lang::En, "Regardez l'écran"), "Look at the screen");
        assert_eq!(localize(Lang::Fr, "Regardez l'écran"), "Regardez l'écran");
        assert_eq!(localize(Lang::En, "texte inconnu"), "texte inconnu");
    }
}
