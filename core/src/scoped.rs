//! Un valor cambiado solo en este hilo y por un rato: los tests del idioma, de
//! los formatos, del complemento y de la captura corren a la vez, cada uno con
//! el suyo.

use std::cell::Cell;
use std::thread::LocalKey;

/// Mientras vive, el hilo usa el valor puesto; al soltarse, el de antes.
#[must_use]
pub struct Scoped<T: 'static> {
    slot: &'static LocalKey<Cell<Option<T>>>,
    before: Option<T>,
}

impl<T> Scoped<T> {
    pub(crate) fn new(slot: &'static LocalKey<Cell<Option<T>>>, value: T) -> Self {
        let before = slot.replace(Some(value));
        Scoped { slot, before }
    }
}

impl<T> Drop for Scoped<T> {
    fn drop(&mut self) {
        self.slot.set(self.before.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static SLOT: Cell<Option<u8>> = const { Cell::new(None) };
    }

    #[test]
    fn nested_values_come_back_in_order() {
        let a = Scoped::new(&SLOT, 1);
        {
            let _b = Scoped::new(&SLOT, 2);
            assert_eq!(SLOT.get(), Some(2));
        }
        assert_eq!(SLOT.get(), Some(1));
        assert_eq!(std::thread::spawn(|| SLOT.get()).join().unwrap(), None);
        drop(a);
        assert_eq!(SLOT.get(), None);
    }
}
