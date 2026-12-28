//! La cola de avisos del notch cerrado (spec del planificador, 6.4; D75):
//! sale uno a la vez, primero las tareas en el orden en que vencieron y
//! después los recordatorios de los contadores (`counter::Reminders`, D53).

use crate::counter::Reminders;
use crate::datetime::LocalDateTime;
use crate::todo::TaskAlert;
use std::collections::VecDeque;

/// Lo siguiente que el notch tiene que avisar, y si suena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Task {
        id: u64,
        sound: bool,
    },
    /// El recordatorio de un contador, por su id (`counter::WATER`, el Agua).
    Counter {
        id: u32,
        sound: bool,
    },
}

/// Los avisos de tareas que esperan (el notch está abierto u otro aviso se ve).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskAlerts {
    queue: VecDeque<(TaskAlert, bool)>,
}

impl TaskAlerts {
    /// Venció un aviso y no puede salir ya: al final de la cola. De cada
    /// tarea espera uno, el último, en el sitio del primero.
    pub fn push(&mut self, alert: TaskAlert, sound: bool) {
        match self.queue.iter_mut().find(|(q, _)| q.id == alert.id) {
            Some(q) => *q = (alert, q.1 || sound),
            None => self.queue.push_back((alert, sound)),
        }
    }

    /// El aviso se veía y lo tapó la apertura automática del Pomodoro: vuelve
    /// el primero, ya sin sonar.
    pub fn requeue_front(&mut self, alert: TaskAlert) {
        self.remove(alert.id);
        self.queue.push_front((alert, false));
    }

    pub fn remove(&mut self, id: u64) {
        self.queue.retain(|(q, _)| q.id != id);
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// El siguiente aviso, ahora que el notch está libre (cerrado y sin aviso a
/// la vista): primero las tareas cuyo aviso siga valiendo, después los
/// contadores a los que aún les haga falta (`wanted`, con su último aviso; D53).
pub fn next_alert(
    tasks: &mut TaskAlerts,
    reminders: &mut Reminders,
    still_valid: impl Fn(&TaskAlert) -> bool,
    wanted: impl Fn(u32, Option<LocalDateTime>) -> bool,
) -> Option<Alert> {
    while let Some((alert, sound)) = tasks.queue.pop_front() {
        if still_valid(&alert) {
            return Some(Alert::Task { id: alert.id, sound });
        }
    }
    reminders.next(wanted).map(|(id, sound)| Alert::Counter { id, sound })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(id: u64) -> TaskAlert {
        TaskAlert {
            id,
            at: LocalDateTime::default(),
            of: None,
            last: false,
        }
    }

    #[test]
    fn tasks_come_before_water() {
        let mut tasks = TaskAlerts::default();
        let mut water = Reminders::default();
        assert_eq!(water.due(0, true), None);
        tasks.push(alert(1), true);
        tasks.push(alert(2), true);
        let mut next = || next_alert(&mut tasks, &mut water, |_| true, |_, _| true);
        assert_eq!(next(), Some(Alert::Task { id: 1, sound: true }));
        assert_eq!(next(), Some(Alert::Task { id: 2, sound: true }));
        assert_eq!(next(), Some(Alert::Counter { id: 0, sound: true }));
        assert_eq!(next(), None);
    }

    #[test]
    fn water_that_is_no_longer_wanted_does_not_show() {
        let mut tasks = TaskAlerts::default();
        let mut water = Reminders::default();
        water.due(0, true);
        assert_eq!(next_alert(&mut tasks, &mut water, |_| true, |_, _| false), None);
    }

    #[test]
    fn pop_skips_tasks_that_are_no_longer_open() {
        let mut tasks = TaskAlerts::default();
        let mut water = Reminders::default();
        tasks.push(alert(1), true);
        tasks.push(alert(2), true);
        assert_eq!(
            next_alert(&mut tasks, &mut water, |a| a.id != 1, |_, _| true),
            Some(Alert::Task { id: 2, sound: true })
        );
        assert!(tasks.is_empty());
    }

    #[test]
    fn a_task_hidden_by_auto_open_returns_without_sound() {
        let mut tasks = TaskAlerts::default();
        let mut water = Reminders::default();
        tasks.push(alert(4), true);
        tasks.push(alert(3), true);
        tasks.requeue_front(alert(3));
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, |_, _| true),
            Some(Alert::Task { id: 3, sound: false })
        );
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, |_, _| true),
            Some(Alert::Task { id: 4, sound: true })
        );
    }

    #[test]
    fn push_does_not_duplicate_and_remove_drops() {
        let mut tasks = TaskAlerts::default();
        tasks.push(alert(1), true);
        tasks.push(alert(1), true);
        tasks.push(alert(2), true);
        tasks.remove(2);
        let mut water = Reminders::default();
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, |_, _| true),
            Some(Alert::Task { id: 1, sound: true })
        );
        assert!(tasks.is_empty());
    }

    #[test]
    fn a_later_alert_of_the_same_task_takes_the_place_of_the_first() {
        let mut tasks = TaskAlerts::default();
        let mut water = Reminders::default();
        let later = TaskAlert {
            at: LocalDateTime::default().add_minutes(30),
            ..alert(1)
        };
        tasks.push(alert(1), true);
        tasks.push(alert(2), true);
        tasks.push(later, false);
        // El primero ya no es el último de la tarea; sin el nuevo no saldría nada.
        let next = next_alert(&mut tasks, &mut water, |a| a.id != 1 || a.at == later.at, |_, _| true);
        assert_eq!(next, Some(Alert::Task { id: 1, sound: true }));
    }
}
