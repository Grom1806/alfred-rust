//! Данные хозяина в поле формы: чего не хватает и сама печать.

use super::{FieldKind, Filled, Pocket, Refused, Slot, fits};
use crate::{Label, Mine, Part, Piece, Secret, Site};

impl Pocket {
    /// Чего не хватает, чтобы поставить `what`. `None`: всё есть.
    #[must_use]
    pub fn missing(&self, what: Mine) -> Option<Part> {
        let mut parts = what.pieces().iter().map(|(part, _)| *part);
        parts.find(|part| self.value(*part).is_none() && !self.is_in_street(*part, what))
    }

    /// Номер дома, который хозяин вписал вместе с улицей.
    fn is_in_street(&self, part: Part, what: Mine) -> bool {
        let numbered = |v: &str| v.chars().any(|c| c.is_ascii_digit());
        part == Part::House
            && what != Mine::One(Part::House)
            && self.value(Part::Street).is_some_and(numbered)
    }

    /// Поставить данные хозяина в поле формы: метки и слова мозга между ними. `asked`: сайт, который
    /// хозяин назвал или на который смотрел, когда просил, а не тот, что назвал мозг.
    ///
    /// # Errors
    /// Данного нет, страница не та или поле не из формы.
    pub fn fill_mine(
        &mut self,
        what: &[Piece],
        asked: &Site,
        slot: &mut dyn Slot,
    ) -> Result<Filled, Refused> {
        fits(slot, asked, FieldKind::Form)?;
        let mut whole = String::new();
        let mut labels = Vec::new();
        for piece in what {
            let mine = match piece {
                Piece::Said(words) => {
                    whole.push_str(words);
                    continue;
                }
                Piece::Mine(mine) => *mine,
            };
            if let Some(part) = self.missing(mine) {
                return Err(Refused::Unknown(part));
            }
            for (part, before) in mine.pieces() {
                if let Some(value) = self.value(*part) {
                    whole.push_str(before);
                    whole.push_str(value);
                }
            }
            labels.push(Label::Mine(mine));
        }
        let value = Secret::new(whole);
        // До печати: напечатанное наполовину тоже нельзя показать мозгу.
        if !self.filled.contains(asked) {
            self.filled.push(asked.clone());
        }
        slot.put(value.text()).map_err(|_| Refused::Slot)?;
        Ok(Filled {
            labels,
            chars: value.text().chars().count(),
        })
    }
}
