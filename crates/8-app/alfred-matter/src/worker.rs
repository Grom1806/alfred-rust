//! Подмастерье: лепит точки и рассчитывает перетекания в стороне, чтобы кадры не ждали.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;

use crate::cloud::{Dot, Halt};
use crate::form::Form;
use crate::stage::{Pouring, Ready};

/// Как собрать точки. `None`: заказ бросили.
pub(crate) type Gathering = Box<dyn FnOnce(&Halt) -> Option<(Vec<Dot>, Form)> + Send>;

/// Что сделать.
pub(crate) enum Order {
    /// Собрать точки: как именно, знает тот, кто просит.
    Gather(Gathering),
    /// Рассчитать перетекание.
    Pour(Pouring),
}

/// Что сделано.
pub(crate) enum Made {
    /// Точки и то, что из них собрано.
    Gathered(Vec<Dot>, Form),
    /// Перетекание, которое можно начинать.
    Poured(Box<Ready>),
    /// Ничего: заказ бросили.
    Dropped,
}

/// Поток подмастерья. Без заказов он спит и ничего не стоит.
pub(crate) struct Worker {
    orders: Option<Sender<(Order, Halt)>>,
    done: Receiver<Made>,
    /// Отмена последнего заказа.
    halt: Halt,
    life: Option<JoinHandle<()>>,
}

impl Worker {
    /// Нанять. `ring` зовётся после каждого готового заказа.
    pub(crate) fn hire(ring: impl Fn() + Send + 'static) -> Self {
        let (orders, todo) = channel::<(Order, Halt)>();
        let (tell, done) = channel();
        let life = std::thread::spawn(move || {
            for (order, halt) in todo {
                let made = match order {
                    Order::Gather(gather) => {
                        gather(&halt).map(|(dots, form)| Made::Gathered(dots, form))
                    }
                    Order::Pour(pour) => pour(&halt).map(|ready| Made::Poured(Box::new(ready))),
                };
                if tell.send(made.unwrap_or(Made::Dropped)).is_err() {
                    return;
                }
                ring();
            }
        });
        Self {
            orders: Some(orders),
            done,
            halt: Halt::default(),
            life: Some(life),
        }
    }

    /// Заказать.
    pub(crate) fn ask(&mut self, order: Order) {
        self.halt = Halt::default();
        if let Some(orders) = &self.orders {
            // Подмастерье живёт столько же, сколько показ; его уход виден в `made`.
            let _ = orders.send((order, self.halt.clone()));
        }
    }

    /// Бросить последний заказ. Ответ на него всё равно придёт: [`Made::Dropped`] или готовое, если
    /// он успел раньше.
    pub(crate) fn stop(&self) {
        self.halt.stop();
    }

    /// Забрать готовое, если оно есть. Ошибка значит, что подмастерья больше нет.
    pub(crate) fn made(&self) -> Result<Option<Made>, Gone> {
        match self.done.try_recv() {
            Ok(made) => Ok(Some(made)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Gone),
        }
    }
}

/// Подмастерье пропал: такое бывает, только если в лепке нашлась ошибка.
#[derive(Debug, thiserror::Error)]
#[error("лепка точек остановилась")]
pub(crate) struct Gone;

impl Drop for Worker {
    fn drop(&mut self) {
        // Без заказов поток уйдёт сам, а начатое бросит: программу закрывают, и ждать нечего.
        self.stop();
        self.orders = None;
        if let Some(life) = self.life.take() {
            let _ = life.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::cloud::{sculpt, wave};
    use crate::flow::Manner;
    use crate::form::Rect;
    use crate::scene::figure_from_json;
    use crate::stage::Stage;

    #[test]
    fn a_new_wish_does_not_wait_for_a_heavy_picture() {
        const TOTAL: usize = 88_000;
        // Сотня больших шаров друг в друге: тяжелее картины мозг почти не напишет.
        let balls = (0..100).map(|at| format!(r#"{{"ball":200,"at":[{at},0,0]}}"#));
        let balls = balls.collect::<Vec<_>>().join(",");
        let heavy = format!(r#"{{"parts":[{{"id":"гора","solids":[{balls}]}}]}}"#);
        let heavy = figure_from_json(&heavy).unwrap();
        let room = Rect {
            x: 200.0,
            y: 700.0,
            w: 600.0,
            h: 100.0,
        };
        let listens = Form::Wave { room };
        let stage = Stage::new(TOTAL, [1920.0, 1080.0], 1.0);
        let task = stage.plan(wave(TOTAL), listens.clone(), Manner::HUG);

        let (tell, told) = channel();
        let mut worker = Worker::hire(move || tell.send(()).unwrap());
        worker.ask(Order::Gather(Box::new(move |halt| {
            let made = sculpt(&heavy, TOTAL, TOTAL * 2 / 3, 11, halt)?;
            Some((made.dots, listens))
        })));
        std::thread::sleep(Duration::from_millis(30));
        let asked = Instant::now();
        worker.stop();
        worker.ask(Order::Pour(Box::new(move |_| Some(task.run()))));
        let next = || {
            told.recv().unwrap();
            worker.made().unwrap()
        };
        if let Some(Made::Gathered(dots, form)) = next() {
            panic!("картину долепили: точек {}, {form:?}", dots.len());
        }
        let Some(Made::Poured(wave)) = next() else {
            panic!("волна не пришла");
        };
        let took = asked.elapsed();
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert!(wave.lands_in() > 0.0);
    }
}
