<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>Un notch vivo para Windows.</b><br>
Su música, sus tiempos, sus tareas, sus archivos y sus baterías, a un vistazo en lo alto de la pantalla.</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=versi%C3%B3n&color=ff8a3d" alt="Última versión"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml/badge.svg?branch=main" alt="Estado del CI"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 y 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 y arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/licencia-MIT-lightgrey" alt="Licencia MIT"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>Español</b></p>

<p align="center"><img src=".github/readme/notchi-es.webp" width="780" alt="El notch se abre desde el reloj, pasa por la música, el Pomodoro, el agua, el estante y las tareas, se cierra y avisa de que se conectaron los auriculares"></p>

Cerrado es un reloj pequeño con la batería. Al llevar el puntero encima se abre, y la rueda cambia de página. Cuando pasa algo, como enchufar el cargador, lo cuenta un momento y vuelve a ser un reloj.

- **Ligero.** Un solo programa de unos 2 MB, escrito en Rust y sin motor web dentro. Con el notch cerrado y nada moviéndose gasta 0 % de CPU y unos 10 MB de memoria.
- **Privado.** Nada sale de su PC salvo la búsqueda de letras, cuando abre las letras, y los calendarios que usted decida conectar.
- **No estorba.** Nunca coge el teclado por su cuenta, y se esconde con juegos, vídeos y presentaciones a pantalla completa.

## Instalar

1. Abra [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **Complementos** → **Notchi** → **Instalar**.
2. Pulse **Abrir**.
3. El notch pregunta **«¿Iniciar con Windows?»**. Elija Sí o No; se cambia después.

Rusty Files lo mantiene al día; Notchi nunca se actualiza solo. Para abrir Configuración, pulse el engranaje del notch abierto o haga clic derecho en su icono de la bandeja.

<details>
<summary><b>Sin Rusty Files</b></summary>

Descargue el zip de su PC de la [última versión](https://github.com/NiAlCa/notchi/releases/latest) (`x64` para la mayoría, `arm64` para ARM), descomprímalo donde lo vaya a dejar y abra `notchi.exe`.

- No está firmado, así que Windows puede avisar antes de abrirlo. La versión trae un `SHA256SUMS.txt` para comprobar la descarga.
- Abierto así, activa **Iniciar con Windows** la primera vez. Se quita en Configuración → General.
- Las versiones nuevas corren de su cuenta: descargue el zip nuevo y cambie el archivo.

</details>

## Qué trae

<table>
<tr>
<td width="50%"><img src=".github/readme/music-es.webp" alt="Página Música: carátula, título, barra de progreso y botones"><br><b>Música</b><br>Carátula, barra de progreso que se puede pulsar, controles y volumen. Con Spotify, YouTube en el navegador y cualquier reproductor que salga en los controles multimedia de Windows.</td>
<td width="50%"><img src=".github/readme/lyrics-es.webp" alt="La letra junto al reproductor, con la línea actual resaltada"><br><b>Letras</b><br>La letra al ritmo de la canción. Un clic en una línea salta allí.</td>
</tr>
<tr>
<td><img src=".github/readme/video-es.webp" alt="Página de vídeo: miniatura ancha y botones de 10 segundos"><br><b>Vídeo</b><br>La miniatura entera, 10 segundos atrás y adelante, y un botón que trae su ventana al frente.</td>
<td><img src=".github/readme/pomodoro-es.webp" alt="Página Pomodoro: anillo, cuenta atrás, Descanso y Concentración"><br><b>Pomodoro</b><br>Concentración y descansos, con las duraciones que quiera. Al acabar cada uno suena un aviso y el notch se abre un momento.</td>
</tr>
<tr>
<td><img src=".github/readme/shelf-es.webp" alt="Página Estante con una imagen, dos documentos y una carpeta"><br><b>Estante</b><br>Suelte archivos y carpetas en el notch, y sáquelos arrastrando a donde quiera. Quitar uno nunca borra el archivo.</td>
<td><img src=".github/readme/clipboard-es.webp" alt="Página Portapapeles con los últimos textos copiados, uno de ellos fijado"><br><b>Portapapeles</b><br>Los últimos textos que copió. Un clic lo vuelve a copiar; fije los que repite. Lo que un gestor de contraseñas marca como privado nunca se guarda.</td>
</tr>
<tr>
<td><img src=".github/readme/water-es.webp" alt="Página Agua: litros de hoy, botón Beber y gráfico por horas"><br><b>Agua</b><br>El total de hoy frente a su objetivo, un gráfico por horas y recordatorios si los quiere.</td>
<td><img src=".github/readme/devices-es.webp" alt="Página Dispositivos con la batería de un mando, un ratón, unos auriculares y un teclado"><br><b>Dispositivos</b><br>La batería de auriculares y ratones Bluetooth, mandos de Xbox y algunos ratones y teclados inalámbricos. Apagada hasta que la encienda.</td>
</tr>
</table>

### Tareas, con planificador

Escriba una tarea y pulse Enter. El planificador enseña el mes: arrastre una tarea a otro día y póngale hora, nota, lista de color o repetición.

<p align="center"><img src=".github/readme/planner-es.webp" width="780" alt="El planificador: el calendario de diciembre a la izquierda; a la derecha, las tareas del día y las que no tienen fecha"></p>

### Google Calendar y TickTick

Conéctelos en Configuración → Calendarios y aparecen junto a sus tareas, en la página Tareas y en el planificador. Se actualizan cada 10 minutos.

- **Google Calendar** (solo lectura, hasta 5 calendarios). En [calendar.google.com](https://calendar.google.com), en un ordenador: Configuración → elija el calendario → *Integrar el calendario* → copie la **Dirección secreta en formato iCal**. Google puede tardar en poner ahí los eventos nuevos.
- **TickTick**. En [ticktick.com](https://ticktick.com): su foto → Configuración → Cuenta → **API Token**. Se ven las tareas con fecha; marcar una la completa en TickTick. Para añadir, editar o reabrir una, púlsela y se abre TickTick.

### Avisa y se va

Auriculares, cargador, batería baja, una tarea a su hora, el agua, Internet perdido y recuperado; y el volumen, el brillo, Bloq Mayús y el idioma del teclado. Apague los que no quiera.

<p align="center"><img src=".github/readme/notices-es.webp" width="830" alt="Seis avisos: auriculares conectados, cargando, batería baja del ratón, una tarea a su hora, hora de beber agua y el volumen"></p>

### Y cuando deja el PC

**Bolitas** ocupa el sitio del reloj: parpadea, mira alrededor, se duerme y saluda al volver.

<p align="center"><img src=".github/readme/closed-es.webp" width="830" alt="El notch cerrado con la hora, con Bolitas despierta y con Bolitas dormida"></p>

## A su gusto

Cinco estilos, del negro liso al cristal líquido, y uno más que sigue el fondo y el color de énfasis de Rusty Files. Elija en qué pantalla sale, su tamaño (del 80 % al 160 %), qué páginas ve y en qué orden, o deje el notch cerrado en una raya. Todo se aplica al momento.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-es.webp">
<img src=".github/readme/settings-light-es.webp" width="700" alt="Configuración, Apariencia: los cinco estilos y los ajustes del cristal líquido">
</picture>
</p>

<details>
<summary><b>Todos los ajustes</b></summary>

| Sección | Qué se cambia |
| --- | --- |
| **General** | Iniciar con Windows · abrir al llegar el puntero (rápido, normal, lento) o con un clic · elevar al pasar · qué hace el clic derecho · idioma |
| **Pantalla** | En qué pantalla sale, o seguir a la principal · su tamaño |
| **Apariencia** | El estilo y, en los de cristal, su desenfoque, transparencia, borde, color y sombra · minimalista · formato de fecha y hora · ocultar en capturas, al compartir pantalla y en pantalla completa |
| **Páginas** | Encender o apagar cada página y cambiar su orden · guardar el historial del portapapeles al cerrar |
| **Avisos y HUD** | Cargador, auriculares e Internet · volumen, brillo, Bloq Mayús e idioma del teclado |
| **Dispositivos** | Leer las baterías inalámbricas · enseñarlas en la barra · aviso de batería baja y su umbral |
| **Mascota** | Si sale Bolitas, y al cabo de cuánto |
| **Música y vídeo** | Letras sincronizadas · ecualizador y miniatura del vídeo en el notch cerrado |
| **Pomodoro** | Preajustes o sus propias duraciones y nombres · qué empieza solo · sonido |
| **Agua** | Objetivo diario y tamaño del trago · recordatorios: desde, hasta y cada cuánto |
| **Tareas** | Avisos de «Es la hora» y cuánto espera Posponer |
| **Calendarios** | Conectar o quitar Google Calendar y TickTick · sincronizar ahora |

</details>

## Su privacidad

- Por su cuenta, Notchi solo se conecta a [LRCLIB](https://lrclib.net), para pedir la letra de una canción (título, artista, álbum y duración), y solo cuando abre las letras.
- Si conecta un calendario, también pregunta directamente a Google Calendar o a TickTick, sin ningún servidor en medio. La dirección secreta y el token se guardan cifrados para su usuario de Windows, y sus eventos nunca se escriben en el disco.
- Nunca pide permisos de administrador.
- Nunca guarda lo que escribe. Para enseñar Bloq Mayús y el idioma del teclado mira cada tecla y la deja pasar; con esos dos avisos apagados, no mira el teclado.
- Sus ajustes y datos se quedan en `%APPDATA%\Notchi`.

## Preguntas

<details>
<summary><b>¿Funciona con mi reproductor de música?</b></summary>

Si sale en los controles multimedia de Windows (los que hay sobre el volumen en la Configuración rápida), sí.
</details>

<details>
<summary><b>¿Gastan más los estilos de cristal?</b></summary>

Sí. El Esmerilado y el Líquido copian lo que hay detrás del notch y mantienen despierta la tarjeta gráfica: cuente con unos 75 MB de memoria y algo de CPU. Los ligeros son Clásico, Ahumado y Claro.
</details>

<details>
<summary><b>Tapa algo que tengo que pulsar.</b></summary>

Un clic derecho en el notch lo deja en una raya. También puede hacerlo más pequeño en Configuración → Pantalla o llevarlo a otra pantalla. Solo el notch coge el ratón; los clics de alrededor pasan.
</details>

<details>
<summary><b>¿Cómo lo quito?</b></summary>

Rusty Files → Complementos → Notchi → Quitar. Sus ajustes se quedan en `%APPDATA%\Notchi`; borre esa carpeta si no los quiere.
</details>

¿Otra cosa, o algo no funciona? [Abra una issue](https://github.com/NiAlCa/notchi/issues).

## Licencia

[MIT](LICENSE). Si usas alguna parte de Notchi en tu proyecto, tienes que conservar su aviso de licencia, que nombra a **NiAlCa** y a **Notchi** y enlaza aquí. Las imágenes las pintó la propia app con datos inventados.
