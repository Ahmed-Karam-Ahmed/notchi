//! Con qué letras pinta Windows un texto, y en qué versión (solo para los
//! tests). Que una letra esté instalada no dice que Windows la use, porque la
//! reserva de cada escritura la elige DirectWrite; ni que mida lo mismo: la
//! misma familia cambia de trazos de una actualización de Windows a otra.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use windows::core::{implement, IUnknown, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, E_NOTIMPL};
use windows::Win32::Graphics::DirectWrite::*;

/// Lo que se apunta de una letra que no tiene dibujo para algo del texto.
pub const NO_GLYPH: &str = "(sin dibujo)";

/// Cada familia, con su versión ("Version 6.00", 6.0; 0 si no la dice).
pub type Fonts = BTreeMap<String, f32>;

/// Un pintor que no pinta: apunta la letra de cada trozo.
#[implement(IDWriteTextRenderer)]
struct Spy {
    fonts: IDWriteFontCollection,
    found: Rc<RefCell<Fonts>>,
}

impl IDWritePixelSnapping_Impl for Spy_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite pasa un puntero válido donde escribir.
        unsafe {
            transform.write(DWRITE_MATRIX {
                m11: 1.0,
                m22: 1.0,
                ..Default::default()
            })
        };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Spy_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Option<&IUnknown>,
    ) -> Result<()> {
        // SAFETY: el trozo y sus `glyphCount` dibujos valen durante la llamada.
        let (font, blank) = unsafe {
            let run = &*run;
            let glyphs = match run.glyphCount {
                0 => &[],
                n => std::slice::from_raw_parts(run.glyphIndices, n as usize),
            };
            let font = run.fontFace.as_ref().map(|f| self.font(f)).transpose()?;
            (font, glyphs.contains(&0))
        };
        let mut found = self.found.borrow_mut();
        found.extend(font);
        if blank {
            found.insert(NO_GLYPH.into(), 0.0);
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Option<&IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Option<&IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Option<&IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Option<&IUnknown>,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl Spy {
    /// La familia de `face` y su versión.
    unsafe fn font(&self, face: &IDWriteFontFace) -> Result<(String, f32)> {
        let font = self.fonts.GetFontFromFontFace(face)?;
        let (mut says, mut exists) = (None, BOOL(0));
        font.GetInformationalStrings(DWRITE_INFORMATIONAL_STRING_VERSION_STRINGS, &mut says, &mut exists)?;
        let says = says.map(|s| english(&s)).transpose()?.unwrap_or_default();
        Ok((english(&font.GetFontFamily()?.GetFamilyNames()?)?, version(&says)))
    }
}

/// El texto en inglés de `strings`, o el primero.
unsafe fn english(strings: &IDWriteLocalizedStrings) -> Result<String> {
    let (mut i, mut exists) = (0, BOOL(0));
    strings.FindLocaleName(&HSTRING::from("en-us"), &mut i, &mut exists)?;
    let i = if exists.as_bool() { i } else { 0 };
    let mut text = vec![0u16; strings.GetStringLength(i)? as usize + 1];
    strings.GetString(i, &mut text)?;
    text.pop();
    Ok(String::from_utf16_lossy(&text))
}

/// El número de "Version 5.05 build 1".
fn version(says: &str) -> f32 {
    says.split_whitespace().find_map(|w| w.parse().ok()).unwrap_or(0.0)
}

/// Las letras con las que se pinta `layout`, y [`NO_GLYPH`] si algo sale en un
/// cuadro vacío.
pub fn of(dwrite: &IDWriteFactory, layout: &IDWriteTextLayout) -> Result<Fonts> {
    let mut fonts = None;
    let found = Rc::<RefCell<Fonts>>::default();
    unsafe {
        dwrite.GetSystemFontCollection(&mut fonts, false)?;
        let spy: IDWriteTextRenderer = Spy {
            fonts: fonts.expect("las letras de Windows"),
            found: found.clone(),
        }
        .into();
        layout.Draw(None, &spy, 0.0, 0.0)?;
    }
    Ok(found.take())
}

/// La reserva de Windows, salvo que los caracteres de `first` a `last` van con
/// `family`: el Windows de otro, en este PC.
pub fn fallback(dwrite: &IDWriteFactory, (first, last, family): (u32, u32, &str)) -> Result<IDWriteFontFallback> {
    let dwrite: IDWriteFactory2 = dwrite.cast()?;
    let name = HSTRING::from(family);
    unsafe {
        let made = dwrite.CreateFontFallbackBuilder()?;
        let range = DWRITE_UNICODE_RANGE { first, last };
        made.AddMapping(&[range], &[name.as_ptr()], None, PCWSTR::null(), PCWSTR::null(), 1.0)?;
        made.AddMappings(&dwrite.GetSystemFontFallback()?)?;
        made.CreateFontFallback()
    }
}
