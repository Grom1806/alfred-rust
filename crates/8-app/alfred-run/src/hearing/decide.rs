//! Решение по финальной фразе: поправки, кандидаты слуха, выбор, вопрос при близких вариантах.

use crate::fast_end::negated;

use super::text::{
    cap, dedupe, diff_segments, only_endings, replace_window, said_to_brain, strip_correction,
};
use super::{
    CLARIFY_WINDOW, Choice, Clarify, Decision, Fixed, Gathered, Hearing, Info, Instant, Pending,
    Probe, key_of_phrase, norm,
};

/// Такое нельзя делать по одной догадке слуха: закрыть, стереть.
const fn risky(p: &Probe) -> bool {
    matches!(p, Probe::Known { trivial: false, .. })
}

/// Такое нельзя делать по одному второму мнению: сверх опасного это всё, что закрывает вкладку или
/// меняет данные хозяина. Настройку легко вернуть.
fn loses(p: &Probe) -> bool {
    use alfred_domain::ActionKind;
    risky(p)
        || matches!(p, Probe::Known { kind: Some(k), .. }
            if k.too_early() && !matches!(k, ActionKind::SetSetting(_)))
}

/// Сколько просьб фразы код понимает.
const fn known_parts(p: &Probe) -> usize {
    match p {
        Probe::Known { parts, .. } => *parts,
        Probe::Unknown => 0,
    }
}

impl Hearing {
    /// Исправление для частичной фразы: выученное и словарь, без второго мнения и вопросов.
    pub(crate) fn fix_partial(
        &mut self,
        text: &str,
        probe: &mut dyn FnMut(&str) -> Probe,
    ) -> String {
        let f = self.fix_if_needed(text, probe);
        if f.text != f.taught && risky(&probe(&f.text)) {
            return f.taught;
        }
        f.text
    }

    /// Слова для мозга по неоконченной фразе: те же, что [`Self::decide`] даст ей в конце, если
    /// второе мнение не вмешается. Иначе догадка мозга не совпала бы с фразой.
    #[cfg(feature = "brain")]
    pub(crate) fn said_so_far(
        &mut self,
        text: &str,
        probe: &mut dyn FnMut(&str) -> Probe,
    ) -> String {
        let g = self.gather(text, None, probe);
        said_to_brain(text, &g.p_text, None, &g.list)
    }

    /// Выученное, затем словарь.
    pub(super) fn fix(&mut self, text: &str) -> Fixed {
        let learned = self.learned.apply(text);
        let mut changed = learned.is_some();
        let taught = learned.unwrap_or_else(|| text.to_owned());
        let c = self.hot.correct(&taught);
        changed |= c.changed;
        Fixed {
            text: c.text,
            taught,
            changed,
            ambiguity: c.ambiguity,
            guess: None,
        }
    }

    /// То же, но коду догадка словаря достаётся, только если с ней он понимает больше: «открой
    /// блакнот». Иначе дело идёт по сказанному: «придёт» звучит как «реддит», «коллег» как «калик».
    fn fix_if_needed(&mut self, text: &str, probe: &mut dyn FnMut(&str) -> Probe) -> Fixed {
        let mut f = self.fix(text);
        if f.text == f.taught {
            return f;
        }
        let heard = known_parts(&probe(&f.taught));
        if known_parts(&probe(&f.text)) > heard {
            return f;
        }
        f.changed = f.taught != text;
        let guess = std::mem::replace(&mut f.text, f.taught.clone());
        if heard == 0 {
            f.guess = Some(guess).filter(|g| !only_endings(&f.taught, g));
        } else {
            f.ambiguity = None;
        }
        f
    }

    /// Решить, что делать с финальной фразой.
    pub(crate) fn decide(
        &mut self,
        raw: &str,
        alt: Option<&Pending>,
        probe: &mut dyn FnMut(&str) -> Probe,
    ) -> Decision {
        // Ответ на вопрос «А или Б?» важнее всего остального.
        if let Some(c) = self.clarify.take()
            && c.at.elapsed() <= CLARIFY_WINDOW
            && let Some(i) = self.pick(&c, raw)
        {
            let o = &c.options[i];
            return Decision::Run {
                text: o.text.clone(),
                said: o.text.clone(),
                lessons: o.lesson.iter().cloned().collect(),
                info: Info::default(),
                // Хозяин сказал «первый», а не фразу целиком.
                own_words: false,
                corrects: false,
            };
        }
        let (body, prefixed) = strip_correction(raw);
        let corrects = self.is_correction(body, prefixed);
        let lessons = self.lessons_for(body, prefixed);
        let g = self.gather(body, alt, probe);
        if let Some(question) = self.ask_if_close(body, &g, probe) {
            return question;
        }
        // Закрыть или стереть можно только по словам, которые расслышал основной слух: фраза,
        // исправленная словарём, и второе мнение такого не решают, сказанное разберёт мозг. Второе
        // мнение, потерявшее «не», не решает ничего.
        let chosen = g.list.iter().find(|t| {
            let p = probe(t);
            let is = |s: &String| norm(s) == norm(t);
            // Не из слов основного слуха и не из догадок словаря о них: второе мнение.
            let guess = !is(&g.p_text) && !g.variants.iter().any(|(_, v)| is(v));
            let unsafe_here = if guess { loses(&p) } else { risky(&p) };
            matches!(p, Probe::Known { .. })
                && (g.spoken.iter().any(is) || !unsafe_here && (negated(t) || !negated(body)))
        });
        let text = match chosen {
            Some(t) => t,
            None if risky(&probe(&g.p_text)) => body,
            None => &g.p_text,
        };
        Decision::Run {
            text: text.to_owned(),
            said: said_to_brain(body, &g.p_text, g.a_text.as_deref(), &g.list),
            lessons,
            info: g.info,
            own_words: !prefixed,
            corrects,
        }
    }

    /// Собрать кандидатов по порядку доверия: основной с поправками, второе мнение (только
    /// если основной не понят или опасен), варианты при неоднозначности словаря, сырой текст.
    pub(super) fn gather(
        &mut self,
        body: &str,
        alt: Option<&Pending>,
        probe: &mut dyn FnMut(&str) -> Probe,
    ) -> Gathered {
        let mut info = Info::default();
        let Fixed {
            text: p_text,
            taught,
            changed,
            ambiguity: p_amb,
            guess,
        } = self.fix_if_needed(body, probe);
        info.corrected = changed;
        let spoken = vec![taught.clone(), body.to_owned()];
        let mut list: Vec<String> = vec![p_text.clone(), taught];
        if changed {
            list.push(body.to_owned());
        }
        list.extend(guess);
        let first = probe(&list[0]);
        let harmless = matches!(first, Probe::Known { .. }) && !loses(&first);
        let mut a_text: Option<String> = None;
        if let Some(pending) = alt
            && !harmless
            && let Some(t) = pending.wait(self.wait).map(String::from)
        {
            let f = self.fix_if_needed(&t, probe);
            info.second = Some(norm(&t) == norm(body) || norm(&f.text) == norm(&p_text));
            info.corrected |= f.changed;
            a_text = Some(f.text.clone());
            list.insert(1, f.text);
            list.extend(f.guess);
            if f.changed {
                list.push(t);
            }
        }
        // Неоднозначность словаря: оба варианта подставлены в целую фразу.
        let mut variants: Vec<(String, String)> = Vec::new();
        if let Some(a) = &p_amb {
            for w in [&a.first, &a.second] {
                variants.push(((*w).to_string(), replace_window(&p_text, a, w)));
            }
            list.extend(variants.iter().map(|(_, t)| t.clone()));
        }
        dedupe(&mut list);
        Gathered {
            list,
            spoken,
            p_text,
            a_text,
            variants,
            heard: p_amb.map(|a| a.heard),
            info,
        }
    }

    /// Переспрос вместо угадывания: два близких кандидата, и хоть один опасен.
    pub(super) fn ask_if_close(
        &mut self,
        body: &str,
        g: &Gathered,
        probe: &mut dyn FnMut(&str) -> Probe,
    ) -> Option<Decision> {
        // Один расслышал «не», а другой нет: опасное до ответа не делается.
        if let Some(a) = &g.a_text
            && negated(a)
            && !negated(body)
            && loses(&probe(&g.p_text))
        {
            return Some(self.ask(
                [
                    Choice::new(&g.p_text, &g.p_text, None),
                    Choice::new(a, a, None),
                ],
                g.info,
            ));
        }
        // Правило А: два распознавателя назвали разные нетривиальные действия.
        if let Some(a) = &g.a_text
            && let (
                Probe::Known {
                    kind: Some(pk),
                    trivial: pt,
                    ..
                },
                Probe::Known {
                    kind: Some(ak),
                    trivial: at,
                    ..
                },
            ) = (probe(&g.p_text), probe(a))
            && pk != ak
            && !(pt && at)
            && let Some((la, lb)) = diff_segments(&g.p_text, a).into_iter().next()
        {
            let lesson = self.lesson(&la, &lb);
            return Some(self.ask(
                [
                    Choice::new(&la, &g.p_text, None),
                    Choice::new(&lb, a, lesson),
                ],
                g.info,
            ));
        }
        // Правило Б: словарь не выбрал между двумя словами, а код сам фразу не понял;
        // оба варианта понятны, действия разные и нетривиальные.
        let [(w1, t1), (w2, t2)] = g.variants.as_slice() else {
            return None;
        };
        if matches!(probe(&g.p_text), Probe::Known { .. }) {
            return None;
        }
        let (
            Probe::Known {
                kind: Some(k1),
                trivial: r1,
                ..
            },
            Probe::Known {
                kind: Some(k2),
                trivial: r2,
                ..
            },
        ) = (probe(t1), probe(t2))
        else {
            return None;
        };
        if k1 == k2 || (r1 && r2) {
            return None;
        }
        let _ = body;
        let mk = |w: &str| g.heard.as_deref().map(|h| (key_of_phrase(h), w.to_owned()));
        Some(self.ask(
            [Choice::new(w1, t1, mk(w1)), Choice::new(w2, t2, mk(w2))],
            g.info,
        ))
    }

    /// Поставить вопрос и сохранить варианты для следующей фразы.
    pub(super) fn ask(&mut self, opts: [Choice; 2], info: Info) -> Decision {
        let question = format!("{} или {}?", cap(&opts[0].label), opts[1].label);
        self.clarify = Some(Clarify {
            options: opts.into(),
            at: Instant::now(),
        });
        Decision::Ask { question, info }
    }
}
