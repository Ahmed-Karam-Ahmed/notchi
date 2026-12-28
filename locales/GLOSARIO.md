# Glosario y guía de estilo de las traducciones

Para quien traduce un catálogo, persona o agente. Reglas del plan (`docs/superpowers/plans/2026-12-22-internacionalizacion.md`, fase 5).

## Cómo añadir un idioma

1. Su fila ya está en `_langs.json`. Cree `<etiqueta>.json` con **todas** las claves de `_source.json`, ordenadas, sangrado de 2 y salto de línea final. No hay que tocar ningún otro archivo compartido. El de una variante (con `parent` en su fila) lleva solo lo que cambia de su idioma padre (D246); un plural, también si los dos piden formas distintas.
2. Traduzca desde el inglés de `_source.json`; mire `es-ES.json` y `fr-FR.json` para entender el sentido, y `files` (dónde sale) si el texto es ambiguo.
3. Lo que deba quedarse igual que el inglés va en `_same/<etiqueta>.json` (lista de claves).
4. `python tools/check_locales.py <etiqueta>` sin errores, y `cargo test --workspace` (el banco de pintado falla si un rótulo sale cortado).

No toque `_source.json`, `es-ES.json` ni `fr-FR.json`.

## Cómo poner al día un idioma

`python tools/check_locales.py <etiqueta>` lista los textos nuevos del código que le faltan ("falta traducir"). Mientras falten salen en inglés; antes de publicar una versión no puede faltar ninguno (`--release`, D229). En una variante, lo que tiene su padre no sale en esa lista: mire los textos nuevos por si ahí se dicen o se escriben de otra forma.

## El texto del instalador

El que lleva `"ctx": "installer"` en `_source.json` sale en el desinstalador, no en la app (D255). No admite `%` ni llaves. Tras cambiarlo: `python tools/installer_messages.py`.

## Reglas generales

- **No se traducen:** Notchi, Rusty Files, LRCLIB, GitHub, Bluetooth, Xbox, HUD, `settings.json`, `--list-actions`, `{…}`, `KB`/`MB`/`GB` y las demás unidades cuando el idioma las escribe igual. `Bolitas` es el nombre de un estilo de la mascota.
- **Iguales en todos los catálogos** (D228):
  - El nombre del archivo de exportación, `Notchi-settings.json`, **no se traduce** (`es-ES` y `fr-FR` ya lo traducían y se quedan así).
  - `HUD`, `LRCLIB`, `GitHub`, `Rusty Files` y `Notchi` se escriben así (`check_locales.py` exige los cuatro primeros).
  - AM y PM: las marcas que use Windows en ese idioma (`a. m.`, `午前`, `ÖÖ`, `SA`); si no tiene propias, `AM` y `PM`.
  - Unidades: las del idioma (`КБ`, `КиБ`), o las latinas si es lo habitual.
  - `Bluetooth` y `Ethernet`: como los llame Windows en ese idioma (en chino, 蓝牙 y 以太网).
  - `Pomodoro`: puede transliterarse o usar el nombre asentado (番茄钟); el mismo en todo el catálogo.
- **Marcadores** (`{n}`, `{name}`, `{time}`…): intactos, los mismos; se pueden cambiar de sitio. En un plural, una forma puede callarse el número, pero `other` lo lleva.
- **Plurales:** las categorías que pide la regla del idioma en `_langs.json` (`check_locales.py` las dice). `many` de es, fr, it y pt es el millón exacto ("{n} de elementos").
- **Longitud:** los rótulos tienen poco sitio (la página mide 420×140). Prefiera la palabra corta natural. El aviso de `check_locales.py` (más del 60 % más largo que el inglés) no falla; manda el banco. Si aun así se corta: otra palabra. Si ninguna cabe sin quedar rara, `{"text": "…", "short": "…"}` (D204): la normal donde quepa y la corta donde no. Solo en textos sin marcadores ni plurales.
- **Espacios:** ninguno al principio ni al final, nunca dos seguidos.
- **Palabras de búsqueda** (textos en minúsculas sin puntuación, de `settings_schema.rs`): escriba las del idioma y conserve las inglesas útiles.
- **Terminología:** la de Windows en ese idioma (bandeja, portapapeles, "No molestar", "Efectos de animación"…).
- **Patrones** (`H`, `mm`, `tt`, `d`, `M`, `y`, `ddd`, `MMM`): las letras no se traducen.

## Por idioma

| Idioma | Tratamiento | Comillas y puntuación | Botones y órdenes |
| --- | --- | --- | --- |
| es-ES | usted | « » | infinitivo |
| fr-FR | vous | « » con espacio fino, `’` | infinitivo |
| de-DE | Sie | „ “ | infinitivo |
| it-IT | tu | « » | imperativo |
| pt-BR | você | “ ” | infinitivo |
| ja-JP | です・ます en explicaciones; nominal en rótulos | 「 」, sin espacio antes de la unidad; paréntesis y dos puntos de ancho medio con espacio | nominal o diccionario |

Para un idioma nuevo: el tratamiento que use Windows en él, y añada su fila en el informe del lote (no aquí si varios traducen a la vez).

## Términos

| Inglés | es-ES | fr-FR | de-DE | it-IT | pt-BR | ja-JP |
| --- | --- | --- | --- | --- | --- | --- |
| Notch | Notch | Notch | Notch | Notch | Notch | ノッチ |
| Pomodoro | Pomodoro | Pomodoro | Pomodoro | Pomodoro | Pomodoro | ポモドーロ |
| Shelf | Estante | Étagère | Ablage | Scaffale | Estante | シェルフ |
| Tasks (To-do) | Tareas | Tâches | Aufgaben | Attività | Tarefas | タスク |
| Clipboard | Portapapeles | Presse-papiers | Zwischenablage | Appunti | Área de transferência | クリップボード |
| HUD | HUD | HUD | HUD | HUD | HUD | HUD |
| Mascot | Mascota | Mascotte | Maskottchen | Mascotte | Mascote | マスコット |
| Rules | Reglas | Règles | Regeln | Regole | Regras | ルール |
| Profile | Perfil | Profil | Profil | Profilo | Perfil | プロファイル |
| Settings | Configuración | Paramètres | Einstellungen | Impostazioni | Configurações | 設定 |
| Glass | Cristal | Verre | Glas | Vetro | Vidro | ガラス |
| Frosted | Esmerilado | Dépoli | Milchglas | Smerigliato | Fosco | すりガラス |
| Liquid glass | Cristal líquido | Verre liquide | Flüssiges Glas | Vetro liquido | Vidro líquido | リキッドガラス |
| Smoked | Ahumado | Fumé | Rauchglas | Fumé | Fumê | スモーク |
| Skin | skin | skin | Skin | skin | skin | スキン |
| Preset | Preajuste | Préréglage | Vorlage | Predefinito | Predefinição | プリセット |
| Style | Estilo | Style | Stil | Stile | Estilo | スタイル |
| Accent | Acento | Accent | Akzent | Accento | Destaque | アクセント |
| Focus | Concentración | Concentration | Fokus | Concentrazione | Foco | 集中 |
| Break | Descanso | Pause | Pause | Pausa | Pausa | 休憩 |
| Reminders | Recordatorios | Rappels | Erinnerungen | Promemoria | Lembretes | リマインダー |
| Notifications | Avisos | Notifications | Hinweise | Avvisi | Avisos | 通知 |
| Do not disturb | No molestar | Ne pas déranger | Nicht stören | Non disturbare | Não incomodar | 応答不可 |
| Closed notch | Notch cerrado | Notch fermé | Geschlossene Notch | Notch chiuso | Notch fechado | 閉じたノッチ |
| Lyrics | Letras | Paroles | Songtexte | Testi | Letras | 歌詞 |
| Counter | Contador | Compteur | Zähler | Contatore | Contador | カウンター |
| Devices | Dispositivos | Appareils | Geräte | Dispositivi | Dispositivos | デバイス |
| Appearance | Apariencia | Apparence | Darstellung | Aspetto | Aparência | 外観 |

No hay "Widget" en los textos de la app.
