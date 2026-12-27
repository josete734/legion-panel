<p align="center">
  <img src="assets/legion-panel.png" alt="" width="90" height="90">
</p>

<h1 align="center">Legion Panel</h1>

<p align="center">
  <strong>Windows 11 en la Legion Go, con los pulgares.</strong><br>
  Cambia de ventana, busca una app, mueve una carpeta o dicta una frase sin soltar la consola.
</p>

<p align="center">
  <a href="https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Panel-0.13.1-win-x64.zip"><strong>Descargar 0.13.1 para Windows x64</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Panel-0.13.1-demo.mp4">Demo de 91 s</a>
  &nbsp; · &nbsp;
  <a href="LEEME.txt">Guía de uso</a>
</p>

[![Inicio con el tema Cobalto, cuatro favoritos y barra plegable](assets/desktop.webp)](https://github.com/josete734/legion-panel/releases/tag/v0.13.1)

**Versión de prueba portátil** para la Legion Go 8APU1 con Windows 11 y procesador x86-64-v3. Conserva Explorer y la configuración de inicio de sesión. Los ejecutables carecen de firma. Consulta las [pruebas en una Legion Go real](DESARROLLO.md#pruebas-en-la-legion-go) y los límites del ensayo.

## En dos minutos

1. Cierra Cometa si la usas, incluido el modo demo. Descarga el [ZIP del panel](https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Panel-0.13.1-win-x64.zip) y compara su [SHA-256](https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Panel-0.13.1-win-x64.zip.sha256) antes de extraerlo en una carpeta nueva. Mantén activas las protecciones de Windows.
2. Con ambos mandos conectados y el modo FPS desactivado, abre `Practicar.exe`. Comprueba los controles y las zonas táctiles. Sal con Esc.
3. Abre `legion-panel.exe` sin elevar permisos. Mueve la selección con la cruceta, pulsa **A** para entrar y **B** para volver. También puedes tocar la pantalla.
4. En **Ajustes → Preferencias** activa la barra y elige sus accesos. Para ver el escritorio de la portada, entra en **Ajustes → Probar escritorio**. Al terminar elige **Salir del ensayo**.

<details>
<summary>Verificar la descarga y retirar el panel</summary>

En PowerShell, desde la carpeta de descarga, compara el resultado con la suma publicada junto al ZIP.

```powershell
Get-FileHash .\Legion-Panel-0.13.1-win-x64.zip -Algorithm SHA256
```

Una suma correcta confirma la integridad del archivo. Si no coincide, descártalo. Si Windows bloquea la ejecución, revisa la procedencia antes de continuar.

El panel funciona sin instalador, servicio ni inicio automático. Para retirarlo, elige **Ajustes → Salir del panel** y retira la carpeta extraída. Si creaste un acceso directo, sigue la [guía de retirada](LEEME.txt). Las preferencias y los favoritos se conservan en `%LOCALAPPDATA%\LegionPanel`.
</details>

## Escribir y dictar

<picture>
  <source media="(prefers-reduced-motion: no-preference)" srcset="https://raw.githubusercontent.com/josete734/legion-panel/main/assets/search.webp">
  <img src="assets/keyboard.webp" width="100%" alt="La lupa abre el teclado en español. Al escribir «ter», la Biblioteca filtra la lista y muestra Terminal.">
</picture>

**En el panel**, pulsa **Y** en Biblioteca o dentro de una carpeta. La búsqueda va mostrando hasta tres coincidencias mientras escribes. El teclado incluye ñ, tildes, números, signos, flechas y deshacer tras borrar el campo. Toca el texto para seleccionarlo entero y vuelve a tocar para situarte al final.

**En otra aplicación**, coloca el cursor donde quieras escribir y toca el teclado de la barra o pulsa **Ctrl + Mayús + F8**. Usa el tacto o el ratón. Si Windows indica dónde está el cursor, el teclado intenta dejarlo a la vista. Puedes moverlo arriba o abajo con la flecha vertical.

| [Teclado flotante](assets/floating.webp) | [Dictado con revisión](assets/voice.webp) |
|:---:|:---:|
| ![Teclado flotante en español con botón de micrófono](assets/floating.webp) | ![Vista previa de la palabra Música con Descartar e Insertar](assets/voice.webp) |

**El micrófono solo se activa al pulsarlo.** Espera a «Escuchando», di una frase y elige **Insertar** o **Descartar**. Hay 15 segundos por intento, incluida la preparación. El mando empieza sobre «Descartar». Insertar una frase no pulsa Intro. Para crear una carpeta aún tendrás que confirmar la operación.

- El dictado necesita un motor SAPI compatible y acceso al micrófono. Legion Panel no guarda grabaciones ni incorpora un servicio de transcripción en la nube. El motor elegido por Windows puede tener sus propias condiciones.
- El teclado flotante no lee el contenido del campo ni utiliza el portapapeles. Se cierra si detecta un cambio de ventana o de control. Varias cajas de una web pueden compartir el mismo control nativo. Comprueba el cursor y evita las contraseñas.
- Algunas aplicaciones protegidas, elevadas o con entrada propia pueden rechazar teclas. El teclado de Windows sigue disponible desde el botón de teclado o con **Legion L + B**.

## A tu manera

| Biblioteca | Archivos |
|:---|:---|
| [![Biblioteca de aplicaciones con cuadrícula de tres columnas](assets/library.webp)](assets/library.webp) | [![Carpeta Documentos con tamaños y acciones por archivo](assets/files.webp)](assets/files.webp) |
| Alterna lista y cuadrícula, oculta aplicaciones y ordena hasta seis favoritos. Inicio muestra los cuatro primeros. La barra ofrece los tres primeros cuando hay espacio y Windows entrega sus iconos. | Busca dentro de la carpeta, ordena por fecha o tamaño, crea carpetas, renombra, copia y mueve con confirmación. |
| **Barra** | **Mezclador** |
| [![Ajustes con vista previa de la barra de escritorio](assets/bar-settings.webp)](assets/bar-settings.webp) | [![Volumen y silencio independientes de cuatro sesiones de audio](assets/mixer.webp)](assets/mixer.webp) |
| Decide si quieres ver Buscar, Teclado, Favoritos, Archivos, Música y Reloj. Al plegar la barra, las ventanas recuperan el espacio reservado. | Toca la batería y entra en Mezclador. Ajusta cada sesión en pasos de cinco puntos o toca su nombre para silenciarla. Si cambias de salida, pulsa Actualizar. |

<details>
<summary><strong>Archivos en la 0.13.1</strong> · Renombrar y mover una foto</summary>

| Cambiar el nombre | Revisar el traslado |
|:---|:---|
| [![Costa norte seleccionado en el teclado con la extensión .jpg separada](assets/rename.webp)](assets/rename.webp) | [![Origen Documentos y destino Documentos / Imágenes antes de mover Costa norte.jpg](assets/transfer.webp)](assets/transfer.webp) |
| El nombre está seleccionado. Escribe para sustituirlo o toca el campo para ir al final. La extensión se conserva. | En una carpeta vacía, toca **Pegar aquí** o pulsa **A**. Revisa las dos carpetas antes de confirmar. Cancelar es la primera opción. El panel no sobrescribe archivos. |

</details>

Las imágenes y la [demo completa](https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Panel-0.13.1-demo.mp4) salen del [renderizador del panel](examples/preview.rs) con datos e iconos de ejemplo. En la demo se simulan el dictado y los cambios de archivos, incluida la foto que pasa de «Costa norte.jpg» a «Cabo.jpg». En Windows se piden los iconos de las aplicaciones instaladas y las ventanas abiertas.

## Atajos

| Acción | Control |
|---|---|
| Mostrar u ocultar el panel | Ctrl + Mayús + F10 |
| Abrir o cerrar el teclado flotante | Ctrl + Mayús + F8 |
| Volver a Inicio durante el ensayo | Ctrl + Mayús + F9 |
| Salir del ensayo desde el supervisor | Ctrl + Mayús + F11 |
| Cambiar de sección o de página | LB / RB o LT / RT |
| Buscar en Ventanas, Favoritos, Biblioteca o una carpeta | Ctrl + F |
| Abrir la bandeja desde el escritorio del ensayo o desde Ajustes | X o F2 |

Los atajos globales dependen de que estén libres. Si no se puede reservar el de salida, el ensayo no empieza.

## Qué sigue haciendo Explorer

Explorer conserva el escritorio de la cuenta, Inicio y la bandeja nativa. En **Ajustes → Bandeja del sistema → Iconos de Windows** puedes consultar los botones visibles compatibles. En la Legion de prueba se detectaron los tres botones de la bandeja clásica.

La [bandeja experimental](BANDEJA.md) recibió dos iconos de otra aplicación de prueba en un escritorio temporal sin Explorer. Se [descarga por separado](https://github.com/josete734/legion-panel/releases/download/v0.13.1/Legion-Bandeja-0.13.1-win-x64.zip) y no hace falta para usar el panel.

El ensayo usa aplicaciones y archivos **reales**. Las preferencias de aspecto del ensayo son temporales. Las operaciones de archivo y los cambios guardados en la biblioteca se conservan. Para borrar archivos, trabajar con rutas de red o gestionar formatos no admitidos, usa el Explorador de Windows.

**No configures el panel como único escritorio de la cuenta.** Sigue pendiente demostrar la recuperación tras un fallo al iniciar sesión. Consulta las [pruebas y el procedimiento de salida](DESARROLLO.md#recuperación).

---

[Notas de la versión](https://github.com/josete734/legion-panel/releases/tag/v0.13.1) · [Compilar y probar](DESARROLLO.md) · [Guía completa](LEEME.txt) · [Avisos de tipografías e iconos](assets)

Proyecto independiente en español. No está afiliado a Lenovo ni a Microsoft.
