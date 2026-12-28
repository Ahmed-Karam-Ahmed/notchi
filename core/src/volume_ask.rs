//! Las órdenes de volumen que esperan a que el dispositivo las atienda (D196).
//!
//! Un dispositivo puede tardar más en cambiar el volumen que la pantalla en
//! pintar un frame del arrastre. Solo importa lo último que se pidió: lo de en
//! medio se junta en vez de hacer cola.

/// Por debajo de esto el volumen es cero.
const SILENT: f32 = 0.001;

/// Lo último que se pidió y aún no se ha aplicado.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeAsk {
    /// El nivel (0..=1), si se pidió alguno.
    pub level: Option<f32>,
    /// Silenciar (true) o quitar el silencio, después del nivel.
    pub muted: Option<bool>,
}

impl VolumeAsk {
    /// Se pide el nivel `level`. Como el deslizador de Windows, moverlo por
    /// encima de cero quita el silencio.
    pub fn set(&mut self, level: f32) {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        self.level = Some(level);
        if level > SILENT {
            self.muted = Some(false);
        }
    }

    /// Se pide silenciar o quitar el silencio.
    pub fn mute(&mut self, muted: bool) {
        self.muted = Some(muted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(steps: &[Result<f32, bool>]) -> (Option<f32>, Option<bool>) {
        let mut a = VolumeAsk::default();
        for s in steps {
            match *s {
                Ok(level) => a.set(level),
                Err(muted) => a.mute(muted),
            }
        }
        (a.level, a.muted)
    }

    #[test]
    fn only_the_last_level_counts() {
        assert_eq!(ask(&[Ok(0.2), Ok(0.3), Ok(0.4)]), (Some(0.4), Some(false)));
        assert_eq!(ask(&[]), (None, None));
    }

    #[test]
    fn the_result_is_the_same_as_one_by_one() {
        // Silenciar tras mover: se queda en silencio, con el nivel puesto.
        assert_eq!(ask(&[Ok(0.4), Err(true)]), (Some(0.4), Some(true)));
        // Mover tras silenciar quita el silencio; bajar a cero, no.
        assert_eq!(ask(&[Err(true), Ok(0.4)]), (Some(0.4), Some(false)));
        assert_eq!(ask(&[Err(true), Ok(0.0)]), (Some(0.0), Some(true)));
        // Solo el silencio: el nivel no se toca.
        assert_eq!(ask(&[Err(true), Err(false)]), (None, Some(false)));
    }

    #[test]
    fn odd_levels_are_clamped() {
        assert_eq!(ask(&[Ok(1.7)]).0, Some(1.0));
        assert_eq!(ask(&[Ok(f32::NAN)]), (Some(0.0), None));
    }
}
