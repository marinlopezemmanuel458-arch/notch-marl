# Notch Marl (Rust)

**Notch Marl** es una app nativa para Windows: una *notch* / *Dynamic Island* que vive
pegada al borde superior de la pantalla, escrita íntegramente en Rust.

No usa Electron, WebView ni frameworks de UI: es una única ventana Win32 *layered* con
transparencia por píxel (`UpdateLayeredWindow`), dibujada con [`tiny-skia`](https://crates.io/crates/tiny-skia)
y texto con [`ab_glyph`](https://crates.io/crates/ab_glyph). Todos los iconos son formas
vectoriales dibujadas a mano; no depende de fuentes de iconos.

![Notch Marl](docs/captura-home.png)

## Píldora minimizada

![Píldora minimizada](docs/pildora-minimizada.png)

**Animación con música:**

![Animación con música](docs/animacion-musica.gif)

## Capturas

| Inicio | Música | Portapapeles |
| --- | --- | --- |
| ![Inicio](docs/tab-home.png) | ![Música](docs/tab-music.png) | ![Portapapeles](docs/tab-clipboard.png) |

| Accesos rápidos | Apps | Rendimiento |
| --- | --- | --- |
| ![Accesos rápidos](docs/tab-quick-actions.png) | ![Apps](docs/tab-apps.png) | ![Rendimiento](docs/tab-performance.png) |

| Enfoque | Notificaciones | Ajustes |
| --- | --- | --- |
| ![Enfoque](docs/tab-focus.png) | ![Notificaciones](docs/tab-notifications.png) | ![Ajustes](docs/tab-settings.png) |

## Características

### Formas y temas

- **Notch**: pegada al borde superior, con las esquinas superiores rectas.
- **Isla flotante**: separada 10 px del borde, con las cuatro esquinas redondeadas.
- **8 temas**: Obsidiana, Grafito, Medianoche, Aurora, Brasa, Rosa, OLED y Glass (estilo *liquid glass*).
- Animaciones de apertura/cierre (desactivables), sombra suave en modo isla y
  auto-ocultado en pantalla completa (se muestra una fina línea que se despliega al
  pasar el ratón por encima).
- Se oculta automáticamente cuando un navegador está en primer plano y reaparece al pasar
  el ratón por la zona de la notch.

### Píldora colapsada

- Reloj (12/24 h, segundos opcionales), batería (color según nivel/carga) y clima.
- Si hay música sonando: muestra la portada, el ecualizador animado y el título en curso.
- Si hay un enfoque activo: cuenta atrás del Pomodoro.
- **Rueda del ratón**: sube/baja el volumen (con isla de volumen).
- **Clic**: abre el panel (fijado). Con *Abrir al pasar el ratón* activado, basta con
  pasar el ratón por encima; el panel se cierra al salir si no lo has fijado con un clic.
- **Clic derecho**: menú contextual (abrir/cerrar panel, anclar arriba / isla flotante,
  tema, salir).
- **Arrastrar archivos** sobre la píldora: se guardan en la bandeja.

### Islas dinámicas

Se despliegan desde la notch, se cierran solas a los 2,6 s (o al hacer clic) y se
encolan mientras el panel está abierto:

| Isla | Cuándo aparece |
| --- | --- |
| Volumen | Al cambiar el volumen con la rueda, la barra o el botón de silencio |
| Brillo | Al subir/bajar el brillo de pantalla (laptops compatibles) |
| Batería | Cargador conectado / desconectado, o batería baja (≤ 15 %) |
| Bloq Mayús | Al activar o desactivar Bloq Mayús |
| Portapapeles | Al copiar texto nuevo |
| Enfoque | Al terminar una sesión de enfoque o un descanso |
| Nota guardada | Al guardar una nota rápida |
| Bandeja | Al soltar archivos sobre la píldora |
| Notificación | Mediante `notch-marl notify "Título" "Mensaje"` o al llegar un aviso |

### Panel expandido (9 pestañas)

- **Inicio**
  - Reloj grande con fecha, batería y **clima** (temperatura y condición, automático por IP).
  - Clic en la línea del clima para actualizarlo.
  - *Ahora suena*: portada, título, app de origen y controles (anterior, play/pausa, siguiente).
  - *Rendimiento*: CPU y RAM en vivo con mini-gráficas, más el uso de GPU (%) si el equipo tiene una.
  - *Enfoque*: anillo con la cuenta atrás, iniciar/pausar, reiniciar y sesiones completadas hoy.
  - *Volumen*: barra arrastrable; clic en el altavoz para silenciar/activar.
- **Música**
  - Portada del álbum (vía SMTC: Spotify, navegadores, VLC, Apple Music, Media Player…).
  - Título, artista, álbum, app de origen.
  - Barra de progreso arrastrable para buscar dentro de la pista.
  - Controles anterior / play-pausa / siguiente y barra de volumen con botón de silencio.
- **Portapapeles**
  - Historial de los últimos textos copiados (hasta 60; los fijados nunca se descartan).
  - Clic en una fila para volver a copiarla; estrella para fijar; papelera para borrar;
    *Limpiar* elimina todo lo no fijado.
  - Rueda del ratón sobre la lista para desplazarse.
  - Ignora los formatos de gestores de contraseñas.
- **Accesos rápidos**
  - Cuadrícula de accesos tipo panel rápido de Windows: Wi‑Fi, Bluetooth, modo avión,
    ahorro de energía, proyectar, pantalla, sonido, notificaciones, VPN, hotspot.
  - Wi‑Fi abre un panel con el interruptor, la red conectada (desconectar), la lista de
    redes visibles (conectar a perfiles guardados o pedir contraseña para redes nuevas).
  - Bluetooth abre un panel con interruptor y dispositivos vinculados.
  - Proyectar ofrece Solo PC / Duplicar / Extender / Solo segunda pantalla.
  - Pantalla permite ajustar el brillo (si el monitor lo soporta) y Sonido el volumen
    y el silencio.
  - Modo avión y ahorro de energía se activan o desactivan desde la app (ahorro de
    energía cambia entre los planes Economizador y Equilibrado).
  - Clic derecho → *Agregar acceso rápido* para añadir más (`Nombre | comando/URI`);
    clic derecho sobre un acceso para quitarlo. Rueda del ratón para desplazarse.
- **Apps (lanzador)**
  - Accesos rápidos a apps y URLs (Explorador, Bloc de notas, Calculadora, Configuración, etc.).
  - Clic para abrir; botón × para quitar.
  - Agrega uno nuevo escribiendo en el campo: Nombre | ruta/comando (o solo la ruta/URL) y pulsa Enter.
- **Rendimiento (juego / app)**
  - Selecciona una app o juego en ejecución desde la lista (o busca/escribe un `.exe`).
  - Muestra en vivo si está en ejecución y su uso de CPU (%) y RAM (MB).
- **Enfoque**
  - Pomodoro con duración de 15, 25 o 50 minutos.
  - Iniciar/pausar, reiniciar y saltar de fase.
  - Al terminar el enfoque empieza automáticamente un descanso de 5 minutos.
  - Contador de sesiones completadas en el día (se reinicia a medianoche).
- **Notificaciones**
  - Historial de los avisos que muestra la notch (portapapeles, batería, enfoque,
    notas, apps…), con hora relativa, scroll y botón *Limpiar*.
  - Al llegar una nueva con la notch minimizada, aparece con una pequeña animación.
- **Ajustes**
  - Forma (Notch / Isla), tema (8 muestras de color).
  - Interruptores: abrir al pasar el ratón, animaciones, oculto en capturas de pantalla
    (`WDA_EXCLUDEFROMCAPTURE`), auto-ocultar en pantalla completa, reloj 24 h, segundos e
    **iniciar con Windows**.
  - Tamaño de letra y tamaño de la notch (minimizada/expandida).

### Atajos y gestos

| Acción | Gesto |
| --- | --- |
| Abrir / cerrar el panel | `Ctrl+Shift+N` o clic en la píldora |
| Cerrar el panel | Botón ⌃ del panel, `Ctrl+Shift+N`, clic derecho → *Cerrar panel* |
| Cambiar de pestaña | Clic en las pestañas o rueda del ratón con el panel abierto |
| Desplazar listas | Rueda del ratón (Portapapeles / Apps / Rendimiento / Ajustes / Accesos rápidos) |
| Volumen | Rueda sobre la píldora colapsada, o arrastra la barra |
| Menú contextual | Clic derecho sobre la píldora o el panel |

### Línea de comandos

```
notch-marl                              Inicia la aplicación
notch-marl notify "Título" "Mensaje"   Muestra una notificación en la isla
notch-marl quit                         Cierra la instancia en ejecución
notch-marl help                         Muestra la ayuda
```

Solo hay una instancia: `notify` y `quit` se comunican con la ventana existente mediante
`WM_COPYDATA`.

## Compilar y ejecutar

Requisitos: Windows 10/11 y una toolchain de Rust estable con el enlazador de MSVC
(Visual Studio Build Tools con «Desarrollo para escritorio con C++»).

```powershell
cargo build --release
.\target\release\notch-marl.exe
```

El binario resultante ronda los 2 MB. Para notificaciones desde scripts:

```powershell
& "$env:USERPROFILE\source\repos\notch-pill-rs\target\release\notch-marl.exe" notify "Compilación" "Terminada en 42 s"
```

### MSIX, permisos y notificaciones de Windows

La app funciona sin empaquetar, pero para leer las notificaciones (toasts) de otras apps
Windows exige **identidad de paquete** y el permiso `userNotificationListener`. Con el
paquete MSIX registrado, la pestaña Notificaciones recibe también los avisos del sistema
y los muestra en la notch.

```powershell
# Desarrollo: registra el paquete suelto desde target\release (requiere modo desarrollador)
.\msix\build-msix.ps1 -Install -Launch

# Generar el .msix (makeappx del Windows SDK)
.\msix\build-msix.ps1 -Pack

# Firmar el .msix con un certificado (huella en Cert:\CurrentUser\My)
.\msix\build-msix.ps1 -Pack -Sign -CertThumbprint <huella>
```

- El manifiesto está en `msix\AppxManifest.xml` con `runFullTrust` y
  `userNotificationListener`.
- Los logos se regeneran con `msix\make-assets.ps1`.
- Para Microsoft Store: sube el `.msix` desde Partner Center (la Store lo firma), o usa
  Azure Trusted Signing/una CA para distribuirlo por GitHub.

### Depuración

- `notch-marl --dump-frames <carpeta>` (solo en compilaciones `debug`): renderiza una
  colección de escenarios de ejemplo a PNG sin abrir la ventana, útil para revisar el
  diseño.
- Variable de entorno `NOTCH_PILL_DEBUG=1`: escribe un registro en
  `%TEMP%\notch-pill-debug.log` con los eventos de ratón y los tiempos de render.

## Notas

- **Consumo de RAM**: en uso normal la app consume alrededor de **10–13 MB** de RAM.
- **Windows Defender**: al ser un ejecutable nuevo/sin firma, Windows Defender puede mostrar un falso positivo. Si pasa, puedes agregar una exclusión para la carpeta/exe o enviar el archivo a Microsoft para su análisis.

## Datos y configuración

Todo se guarda en `%APPDATA%\NotchPill`:

- `settings.json`: forma, tema, interruptores del panel de ajustes y duración del enfoque.
- `data.json`: notas, portapapeles, bandeja y estado del enfoque.

La escritura es atómica (`.json.tmp` + renombrado). Si se cierra la aplicación con el
enfoque en marcha, la cuenta atrás se reanuda donde estaba al volver a abrirla.

## Estructura del proyecto

| Archivo | Contenido |
| --- | --- |
| `src/main.rs` | CLI, registro de la clase de ventana, bucle de mensajes |
| `src/app.rs` | Estado `App`, entrada de ratón/teclado, acciones, persistencia, `wndproc` |
| `src/render.rs` | Dibujo con `tiny-skia`: píldora, panel, pestañas, islas, iconos vectoriales |
| `src/worker.rs` | Hilo de fondo: SMTC (medios), Core Audio, batería, CPU/RAM, pantalla completa |
| `src/platform.rs` | Ventana layered, portapapeles, DPI/monitor, abrir archivos, rutas |
| `src/model.rs` | Temas, ajustes, datos de la app y utilidades de formato |
| `src/dump.rs` | Volcado de fotogramas de ejemplo (solo `debug`) |


