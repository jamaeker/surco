# Surco

[English](README.md) · **Castellano**

CLI, **TUI interactivo con portadas** y **servidor MCP** en Rust para gestionar tu biblioteca de Spotify (compatible con los endpoints de la Web API de Spotify 2026).

![Surco en una terminal: biblioteca, cola de reproducción, lista de canciones, portada y reproductor](docs/captura.png)

<sub>Captura de demostración con canciones, artistas y portada inventados.</sub>

- Explora tu biblioteca, playlists, discografías y novedades, con portadas en la terminal.
- Controla la reproducción, la cola, el volumen y los dispositivos con teclado o ratón.
- Consulta letras sincronizadas desde tus archivos `.lrc`.
- Gestiona playlists desde la línea de comandos o desde un asistente de IA por MCP.

## Inicio rápido

Con [Rust](https://rustup.rs) y una cuenta de Spotify Premium:

```bash
git clone https://github.com/jamaeker/surco.git
cd surco
cargo install --path . --locked
surco setup   # te guía para crear y guardar tu Client ID
surco         # abre la interfaz
```

Los detalles de cada paso están más abajo. Si algo falla, mira [Solución de problemas](#solución-de-problemas).

> Proyecto personal no oficial, sin relación con Spotify. La interfaz está en español e inglés.

## Requisitos

- Una cuenta de **Spotify Premium** y tu propia app en el [panel de desarrolladores](https://developer.spotify.com/dashboard). Surco no incluye ninguna clave.
- **Rust 1.89** o posterior ([rustup.rs](https://rustup.rs)).
- macOS o Linux. Las teclas multimedia del sistema solo funcionan en macOS.
- Una terminal con una fuente [Nerd Font](https://www.nerdfonts.com/) para los iconos. Con Ghostty, Kitty o iTerm2 las portadas se ven a máxima calidad.

## Configura tu Client ID de Spotify

1. Entra en el [panel de desarrolladores](https://developer.spotify.com/dashboard) y pulsa **Create app**.
2. Pon el nombre y la descripción que quieras.
3. En **Redirect URIs** añade exactamente `http://127.0.0.1:8888/callback` (con `localhost` no funciona).
4. Si te pide elegir una API, marca **Web API**. Acepta los términos y guarda.
5. Copia el **Client ID** y ejecuta:

```bash
surco setup
```

El asistente te pide el Client ID, lo guarda y abre el navegador para que autorices tu cuenta. **No necesitas el Client secret**: Surco usa OAuth con PKCE.

También puedes indicar el Client ID con la variable `SPOTIFY_CLIENT_ID` o la opción `--client-id`, que tienen prioridad sobre el guardado. Para volver a iniciar sesión, usa `surco login`.

Las apps personales de Spotify admiten hasta cinco usuarios autorizados y son para uso no comercial. Por eso cada persona debe usar la suya.

### Idioma

Surco usa el idioma del sistema: español si lo tienes en español e inglés en los demás casos. Para cambiarlo, pulsa `T` dentro de la app o ejecuta:

```bash
surco language en   # o es
```

La elección se guarda. Para una sola ejecución, usa `--lang en` o la variable `SURCO_LANG`.

### Dónde se guardan tus datos

| | macOS | Linux |
|---|---|---|
| Client ID y sesión | `~/Library/Application Support/surco/` | `~/.config/surco/` |
| Portadas en caché | `~/Library/Caches/surco/covers/` | `~/.cache/surco/covers/` |

`config.json` y `token.json` solo los puede leer tu usuario. No compartas `token.json`: da acceso a tu cuenta. Para cerrar la sesión, bórralo y retira el acceso en [spotify.com/account/apps](https://www.spotify.com/account/apps/).

### Opcional: reproducir sin abrir Spotify

Surco controla el dispositivo de Spotify que tengas abierto. Si instalas [Spotify Soloist](https://developer.spotify.com/personal/documentation/soloist), puede reproducir por sí mismo. Genera tu propia clave en el panel de desarrolladores y ejecuta:

```bash
surco soloist setup   # te pide la clave
surco soloist pair    # empareja el dispositivo una sola vez
```

## TUI interactivo

```bash
surco
# o explícitamente:
surco tui
```

En la primera apertura, elige una sección en la biblioteca de la izquierda, muévete con las flechas y pulsa `Enter` sobre una canción para reproducirla. Necesitas un dispositivo de Spotify abierto (móvil, escritorio o web) o [Soloist](#opcional-reproducir-sin-abrir-spotify). Pulsa `D` para elegir dónde suena y `?` para ver la ayuda.

### Atajos de teclado

Casi todo funciona también con el ratón: botones, pestañas, cabeceras, nombres de artista y álbum, cola y barra de progreso.

| Navegación | |
|---|---|
| `↑` `↓` o `j` `k` | Mover la selección |
| `Tab` `←` `→` | Cambiar entre biblioteca y contenido |
| `Enter` | Abrir una playlist, álbum o artista, o reproducir la canción |
| `Esc` | Volver a la vista anterior o limpiar el filtro |
| `i` / `o` | Abrir el artista / el álbum de la canción |
| `w` | Ir a «Sonando ahora» |
| `/` | Filtrar por canción, artista, álbum o año |
| `s` | Buscar en todo Spotify |
| `1` `2` `3`… | Cambiar de pestaña en Buscar, Recientes y Top música |

| Reproducción | |
|---|---|
| `Espacio` | Pausar o reanudar |
| `[` / `]` | Canción anterior / siguiente |
| `+` / `-` | Subir / bajar el volumen |
| `z` / `R` | Aleatorio / repetición |
| `D` | Elegir dispositivo |
| `c` / `L` | Ver la cola / las letras |
| `f` / `A` | Guardar en favoritos / añadir a una lista la canción que suena |

| Biblioteca | |
|---|---|
| `a` | Añadir la canción seleccionada a una playlist o a *Me gusta* |
| `n` / `e` | Crear / editar una playlist |
| `d` | Borrar una playlist o quitar una canción o un álbum (pide confirmación) |
| `r` | Recargar |
| `T` | Cambiar el idioma entre español e inglés |
| `?` / `q` | Ayuda / salir |

### Reproductor y acciones

- Haz clic en la barra de progreso para saltar a otra posición. El tramo reproducido cambia de verde a ámbar y luego a rojo. El tiempo a la derecha queda fuera de la zona de clic.
- En la tabla de canciones, haz clic en una cabecera para ordenar. Otro clic invierte el orden y el tercero lo restablece. También puedes pulsar la cabecera `#`. Al reproducir desde una vista ordenada, Surco envía hasta 50 pistas de Spotify a partir de la selección.
- Los textos largos se desplazan en la fila seleccionada y en el reproductor.
- El título de la pestaña de la terminal muestra la canción que suena.
- Pulsa `c` para consultar la cola de Spotify. Usa las flechas o la rueda para recorrerla y `Enter` o un clic para reproducir una canción. La cola se actualiza al cambiar de pista. En ventanas grandes (145 columnas o más y altura suficiente) también aparece fija debajo de la biblioteca: la rueda la desplaza, un clic en una canción la reproduce y un clic en el título abre la vista completa.
- Pulsa `L` para ver letras sincronizadas. Guarda tus archivos LRC en UTF-8 en la carpeta `lyrics` de la configuración de Surco (en macOS, `~/Library/Application Support/surco/lyrics/`; en Linux, `~/.config/surco/lyrics/`). Usa el nombre `ID_de_Spotify.lrc` o `Artista - Título.lrc`. Si falta el archivo, el panel muestra la ruta esperada. Se admiten varias marcas de tiempo por línea y el ajuste `[offset:...]` en milisegundos.
- En ambos paneles, `r` actualiza y `Esc` cierra. Puedes seguir usando la barra de progreso, el espacio y las teclas `[` y `]`.

## Subcomandos CLI

```bash
surco playlists
surco tracks <playlist_id>
surco liked --limit 100
surco search "Daft Punk"
surco create-playlist "Focus" --description "Para programar"
surco add <playlist_id> spotify:track:...
surco remove <playlist_id> spotify:track:...
surco delete-playlist <playlist_id>
```

Ejecuta `surco --help` para verlos todos.

## Servidor MCP (`surco mcp`)

El mismo binario expone un servidor MCP por `stdio` con 17 herramientas (`list_playlists`, `get_playlist_tracks`, `create_playlist`, `update_playlist`, `delete_playlist`, `add_tracks_to_playlist`, `remove_tracks_from_playlist`, `reorder_playlist_tracks`, `list_liked_tracks`, `list_saved_albums`, `get_album_tracks`, `save_to_library`, `remove_from_library`, `search_spotify`, `get_currently_playing`, `playback_control`, `get_me`).

Configúralo una vez con `surco setup` y añádelo a tu cliente MCP:

```json
{
  "mcpServers": {
    "surco": { "command": "surco", "args": ["mcp"] }
  }
}
```

Si el cliente no encuentra el comando, usa la ruta completa (`~/.cargo/bin/surco` con tu carpeta de usuario).

## Solución de problemas

| Problema | Qué hacer |
|---|---|
| Spotify muestra `INVALID_CLIENT` o un error de *redirect URI* | Comprueba que el Client ID es correcto y que tu app incluye exactamente `http://127.0.0.1:8888/callback`. |
| «No pude abrir el puerto local 127.0.0.1:8888» | Otro programa usa el puerto 8888. Ciérralo y ejecuta `surco login`. |
| Error 403 al usar una cuenta distinta de la tuya | Añade esa cuenta a los usuarios autorizados de tu app en el panel de desarrolladores. |
| «No se pudo reproducir» o no suena nada | Abre Spotify en algún dispositivo y elígelo con `D`. |
| «No se pudo refrescar el token» | Vuelve a iniciar sesión con `surco login`. |
| Aparecen cuadrados en lugar de iconos | Elige una [Nerd Font](https://www.nerdfonts.com/) en tu terminal. |
| La portada se ve pixelada | Tu terminal no admite imágenes. Prueba con Ghostty, Kitty o iTerm2. |
| No aparece el panel «A continuación» | Agranda la ventana a 145 columnas o más, o pulsa `c`. |
| `surco: command not found` | Añade `~/.cargo/bin` a tu `PATH`. |

Para actualizar, ejecuta `git pull` y `cargo install --path . --locked` en la carpeta del proyecto.

## Desarrollo

```bash
cargo test --locked
cargo run
```

Al informar de un error, no incluyas `token.json` ni tu Client ID.

## Licencia

[MIT](LICENSE)
