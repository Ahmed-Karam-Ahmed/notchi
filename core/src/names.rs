//! Los enums que se escriben por su nombre en un archivo: cada variante dice
//! una sola vez cómo se llama en él y, si se enseña, qué lee el usuario.

/// Define un enum sin valores con [`ALL`], `name`, `from_name`, `read` y su
/// `Serialize` (el nombre), en el orden de sus variantes. Sin `= "nombre"`, el
/// nombre es el de la variante; con `=> Text`, además tiene `LABELS` y `label`.
/// El texto se escribe entero (`Text::new("…")`): así lo ve el escáner de
/// `core/tests/catalog.rs`.
///
/// [`ALL`]: crate::notify::Kind::ALL
macro_rules! names {
    ($(#[$meta:meta])* $vis:vis enum $t:ident {
        $($(#[$vmeta:meta])* $v:ident $(= $name:literal)? => $label:expr),+ $(,)?
    }) => {
        names! { $(#[$meta])* $vis enum $t { $($(#[$vmeta])* $v $(= $name)?),+ } }

        impl $t {
            /// Lo que lee el usuario, en el orden de `ALL`.
            pub const LABELS: [$crate::i18n::Text; Self::ALL.len()] = [$($label),+];

            pub fn label(self) -> &'static str {
                Self::LABELS[self as usize].get()
            }
        }
    };
    ($(#[$meta:meta])* $vis:vis enum $t:ident {
        $($(#[$vmeta:meta])* $v:ident $(= $name:literal)?),+ $(,)?
    }) => {
        $(#[$meta])*
        $vis enum $t { $($(#[$vmeta])* $v),+ }

        impl $t {
            pub const ALL: [$t; [$(stringify!($v)),+].len()] = [$($t::$v),+];
            const NAMES: [&'static str; Self::ALL.len()] = [$(names!(@name $v $($name)?)),+];

            /// Cómo se escribe en el archivo.
            pub fn name(self) -> &'static str {
                Self::NAMES[self as usize]
            }

            /// El de ese nombre, si esta versión lo conoce.
            pub fn from_name(name: &str) -> Option<$t> {
                Self::NAMES.iter().position(|n| *n == name).map(|i| Self::ALL[i])
            }

            /// El que dice un campo leído de un archivo, si está y se conoce.
            pub fn read(field: Option<&serde_json::Value>) -> Option<$t> {
                field?.as_str().and_then(Self::from_name)
            }
        }

        impl serde::Serialize for $t {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.name())
            }
        }
    };
    (@name $v:ident) => {
        stringify!($v)
    };
    (@name $v:ident $name:literal) => {
        $name
    };
}
