<p align="center">
  <img src="assets/legion-panel.png" alt="" width="90" height="90">
</p>

<h1 align="center">Legion Panel</h1>

<p align="center">
  <strong>Windows 11 en la Legion Go, con los pulgares.</strong><br>
  Coloca dos ventanas lado a lado, mueve fotos entre carpetas y dicta una frase sin soltar la consola.
</p>

<p align="center">
  <a href="https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Panel-0.14.1-win-x64.zip"><strong>Descargar 0.14.1 para Windows x64</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Panel-0.14.1-demo.mp4">Ver la demo de 94 s</a>
  &nbsp; · &nbsp;
  <a href="LEEME.txt">Guía de uso</a>
</p>

[![Inicio con el tema Cobalto, cuatro favoritos y barra plegable](assets/desktop.webp)](https://github.com/josete734/legion-panel/releases/tag/v0.14.1)

> **Proyecto en pausa desde el 28 de diciembre de 2026.** La descarga y el vídeo corresponden a la 0.14.1. El código de `main` corresponde a la 0.19.0 experimental. Durante una prueba con Legion Space el supervisor recuperó Explorer. La causa sigue pendiente de diagnóstico. [Estado y próximos pasos](DESARROLLO.md#punto-de-reanudación).

Para la Legion Go 8APU1 con Windows 11 y procesador x86-64-v3. **Mantén Explorer como escritorio de la cuenta** si pruebas el panel. Los ejecutables carecen de firma. Mantén activas las protecciones de Windows y comprueba la procedencia y la suma del archivo antes de abrirlo.

## Escritorio 0.19.0

- Abre **Ajustes** desde la izquierda de la barra de Inicio. **Salir o apagar** está dentro de Ajustes. La ayuda sigue en Y o F1.
- La barra admite un gesto hacia arriba desde la línea inferior. Falta validar en la consola la vuelta desde Legion Space con el gesto y **Inicio**. El atajo de Inicio es Ctrl + Mayús + F9.
- Abre la bandeja para distinguir la conexión a Internet indicada por Windows del enlace local. Una aplicación puede fallar aunque Windows detecte acceso.
- Los menús cambian de página en un solo repintado. El foco, la navegación dentro de las listas y el movimiento reducido conservan su propio comportamiento.

## Primer uso de la 0.19.0

Estas instrucciones corresponden a una [compilación local](DESARROLLO.md#compilación). La última descarga publicada es la [0.14.1](#probar-la-descarga-pública-0141).

Si has configurado el panel como escritorio de la cuenta mediante la herramienta de desarrollo, [restaura primero Explorer](DESARROLLO.md#escritorio-de-la-cuenta-instalada) antes de actualizar, cambiar de versión o desinstalar. El instalador convencional mantiene el escritorio de Windows.

Elige entre instalación y portátil. Cierra antes Cometa, incluso en modo demo, y sal de cualquier otra copia desde Ajustes.

- **Instalación para tu cuenta.** Abre `Legion-Instalar-0.19.0-win-x64.exe` sin elevar permisos. Revisa la ubicación, elige **Instalar 0.19.0 para mí** y luego **Abrir el asistente**. También puedes abrirlo después desde el menú Inicio. El panel solo se abrirá al iniciar sesión si lo activas aparte.
- **Actualizar desde la 0.18.0 instalada con Explorer como escritorio.** Elige **Instalar 0.19.0 y usarla en Inicio**. La versión anterior queda en su carpeta y el acceso de Inicio pasa a la nueva. La bienvenida ya completada se conserva. Para volver, sal del panel y abre el instalador de la 0.19.0. Elige **Volver a 0.18.0**.
- **Portátil.** Extrae el ZIP en una carpeta nueva. Comprueba los once archivos con `.\Laboratorio.exe verificar`. Abre `legion-panel.exe` y entra en **Ajustes → Preferencias → Asistente inicial**. El comando `.\legion-panel.exe --configurar` abre el asistente incluso si esa misma copia está oculta.

**Comprobar equipo** revisa Windows, el paquete, Explorer, el inicio de sesión, los atajos y una copia de 32 KiB en la carpeta temporal. En **Mandos y tacto**, elige **Ya hice Práctica** si ya lo comprobaste o **Abrir Práctica** si quieres probar los controles. Puedes saltar el micrófono, la salida de audio y la conexión a Neo por separado. El resumen distingue lo probado de lo pendiente. **Ahora no** permite aplazar la guía.

**Conserva el instalador fuera de la carpeta de la aplicación.** Vuelve a abrirlo para retirar la versión verificada o regresar a una instalación anterior reconocida. Si activaste el arranque automático, desactívalo desde la copia correspondiente y sal del panel primero. La [guía de entrega y retirada](LEEME.txt) explica qué se conserva. Las copias portátiles se gestionan por separado y comparten preferencias.

## Probar la descarga pública 0.14.1

1. Cierra Cometa si la usas, incluido el modo demo. Descarga el [ZIP del panel](https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Panel-0.14.1-win-x64.zip) y compara su [SHA-256](https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Panel-0.14.1-win-x64.zip.sha256) antes de extraerlo en una carpeta nueva. Mantén activas las protecciones de Windows.
2. Con ambos mandos conectados y el modo FPS desactivado, abre `Practicar.exe`. Comprueba los controles y las zonas táctiles. Sal con Esc.
3. Abre `legion-panel.exe` sin elevar permisos. Mueve la selección con la cruceta, pulsa **A** para entrar y **B** para volver. También puedes tocar la pantalla.
4. En **Ajustes → Preferencias** activa la barra y elige sus accesos. En la candidata están en **Panel y barra**. Para ver el escritorio de la portada, entra en **Ajustes → Probar escritorio**. Al terminar, vuelve al escritorio de Windows desde Ajustes.

<details>
<summary>Verificar la descarga y retirar el panel</summary>

En PowerShell, desde la carpeta de descarga, compara el resultado con la suma publicada junto al ZIP.

```powershell
Get-FileHash .\Legion-Panel-0.14.1-win-x64.zip -Algorithm SHA256
```

Una suma correcta confirma la integridad del archivo. Si no coincide, descártalo. Si Windows bloquea la ejecución, revisa la procedencia antes de continuar. Una vez extraído el paquete, `.\Laboratorio.exe verificar` comprueba sus once archivos desde la carpeta nueva. La [comprobación](LABORATORIO.md) funciona incluso si Windows bloquea los scripts.

El panel funciona sin instalador ni servicio, y solo se abre al iniciar sesión si lo activas. Para retirarlo, desactiva **Abrir al iniciar sesión** si lo usas, elige **Ajustes → Salir del panel** y retira la carpeta extraída. Si creaste un acceso directo, sigue la [guía de retirada](LEEME.txt). Las preferencias y los favoritos se conservan en `%LOCALAPPDATA%\LegionPanel`.
</details>

## Dos carpetas a la vez

En la candidata, **Ventanas → carpeta** abre Archivos en una ventana grande. En horizontal, **Dos paneles** o **F6** deja a la vista el origen y el destino. Con los mandos, cambia de pestaña con izquierda o derecha. Con los dedos, toca **Activar y actualizar** en la otra lista.

| Una lista con accesos laterales | Dos paneles con una copia preparada |
|---|---|
| [![Vista de Documentos con el nombre completo del PDF seleccionado](assets/files-wide.webp)](assets/files-wide.webp) | [![Vista de Documentos a la izquierda y Descargas activa a la derecha con Pegar aquí](assets/files-panes.webp)](assets/files-panes.webp) |
| La cabecera se queda en su sitio aunque cambie el número de archivos. En **Vista de archivos** elige el tamaño de la ventana y la densidad de filas. | La parte atenuada muestra la última lectura de la otra carpeta. Al activarla se vuelve a leer. Antes de confirmar puedes revisar los nombres y rutas completos. |

| Documentos e Imágenes | Vista previa |
|:---|:---|
| [![Transferencia preparada en Documentos, pestaña Imágenes y botón Pegar aquí](assets/folders.webp)](assets/folders.webp) | [![Vista previa de Costa norte.jpg con flechas de navegación, resolución y carpeta de origen](assets/preview.webp)](assets/preview.webp) |
| Elige **Copiar a…** o **Mover a…**. Cambia de pestaña con las flechas, toca **Pegar aquí** y revisa el destino. Cada pestaña conserva su orden, su filtro y lo que hayas marcado, y Archivos se abre donde lo dejaste. | Pulsa **Espacio** o elige **Vista previa** en Acciones. Consulta fotos PNG y JPEG o las primeras líneas de TXT y Markdown. Usa las flechas de la vista previa o **LT / RT** para recorrer las fotos o los textos de la carpeta. |

- **Seleccionar varios**, en Acciones o con **Ctrl + Espacio**, permite copiar, mover o enviar a la Papelera todo lo marcado de una vez. Si algo falla, el panel se detiene ahí y dice cuántos llevaba.
- **Buscar en las subcarpetas** sigue con lo que hayas escrito en el filtro de una carpeta. Con el mando, cierra el teclado y pulsa **X**. Con el orden Nombre, cada resultado dice en qué carpeta está, e **Ir a su carpeta** te lleva hasta él. Se comparan los nombres durante ocho segundos como mucho.
- **Duplicar** crea una copia junto al original. Conserva la extensión y propone un nombre libre antes de pedir confirmación.
- **Extraer todo**, en las acciones de un ZIP, saca lo que contiene a una carpeta nueva junto a él. La carpeta solo recibe su nombre cuando no falta nada. Si lo cancelas o algo falla a medias, lo que había salido va a la Papelera. Si no cabe en ella, o la unidad no tiene, se queda como «Extracción incompleta».
- **Unidades y tarjetas SD** abre los USB, las tarjetas y los demás discos. Puedes copiar en ellos y ordenar lo que tienen. En un USB o una tarjeta no hay Papelera, así que el panel no ofrece borrar. Las carpetas de Windows y de los programas son de solo lectura.
- **Abrir** y **Abrir con…** encabezan las acciones de un archivo, para los tipos que el panel admite. En un ZIP, antes va **Extraer todo**. Nada se abre sin confirmarlo.
- **Enviar a la Papelera**, en Acciones o con **Supr**, pide confirmación. Lo que no cabe en la Papelera no se borra. El panel nunca la vacía ni borra para siempre.
- **Ctrl + Z** permite deshacer el último borrado, traslado o cambio de nombre desde la carpeta afectada, hasta que hagas otro cambio o salgas del panel. Si eran varios, vuelven todos. Si el nombre está ocupado, el panel deja los dos elementos como están.
- **Ctrl + N** crea un archivo de texto vacío y **Ctrl + Mayús + N** una carpeta. La operación siempre pide confirmación.
- **Copiar, Duplicar y Extraer todo siguen en segundo plano**, aunque ocultes el panel o cambies de aplicación. **Volver** no cancela; para eso está **Cancelar copia** o **Cancelar extracción**. Mientras tanto, el destino muestra «Copia incompleta» o «Extracción incompleta», y el nombre definitivo solo aparece al acabar.

## Escribir y dictar

<picture>
  <source media="(prefers-reduced-motion: no-preference)" srcset="https://raw.githubusercontent.com/josete734/legion-panel/main/assets/search.webp">
  <img src="assets/keyboard.webp" width="100%" alt="La lupa abre el teclado en español. Al escribir «ter», la Biblioteca filtra la lista y muestra Terminal.">
</picture>

**En el panel**, pulsa **Y** en Biblioteca o dentro de una carpeta. La búsqueda va mostrando las primeras coincidencias mientras escribes. El teclado incluye ñ, tildes, números, signos, flechas y deshacer tras borrar el campo. Toca el texto para seleccionarlo entero y vuelve a tocar para situarte al final.

**En otra aplicación**, coloca el cursor donde quieras escribir y toca el teclado de la barra o pulsa **Ctrl + Mayús + F8**. Usa el tacto o el ratón. Si Windows indica dónde está el cursor, el teclado intenta dejarlo a la vista. Puedes moverlo arriba o abajo con la flecha vertical.

| [Teclado flotante](assets/floating.webp) | [Dictado con revisión](assets/voice.webp) |
|:---:|:---:|
| ![Teclado flotante en español con botón de micrófono](assets/floating.webp) | ![Vista previa de la palabra Música con Descartar e Insertar](assets/voice.webp) |

**El micrófono solo se activa al pulsarlo.** Espera a «Escuchando», di una frase y elige **Insertar** o **Descartar**. Hay 15 segundos por intento, incluida la preparación. El mando empieza sobre «Descartar». Insertar una frase no pulsa Intro. Para crear una carpeta aún tendrás que confirmar la operación.

- El dictado necesita un motor SAPI compatible y acceso al micrófono. Legion Panel no guarda grabaciones ni incorpora un servicio de transcripción en la nube. El motor elegido por Windows puede tener sus propias condiciones.
- El teclado flotante no lee el contenido del campo ni utiliza el portapapeles. Se cierra si detecta un cambio de ventana o de control. Varias cajas de una web pueden compartir el mismo control nativo. Comprueba el cursor y evita las contraseñas.
- Algunas aplicaciones protegidas, elevadas o con entrada propia pueden rechazar teclas. El teclado de Windows sigue disponible desde el botón de teclado o con **Legion L + B**.

## A tu manera

La candidata incorpora estas opciones en **Ajustes → Preferencias**.

- **Apariencia** permite probar cinco fondos, cuatro modos de color, seis acentos y tres tamaños de texto de lista. Aplica la combinación o descártala con B.
- **Mando** permite cambiar la zona muerta, la repetición y dos pares de botones. Prueba los controles antes de guardar. En **Controles táctiles**, elige el lado de la acción principal y la altura de cada pulgar.
- **Espacio y rendimiento** muestra el consumo del panel y el espacio disponible. **Optimizar panel** activa el modo ligero y libera imágenes de la caché del panel. Puedes volver al modo normal. La limpieza de temporales requiere elegir duplicados antiguos de la configuración y confirmar su eliminación. La limpieza general se revisa en Windows.
- **Hablar con Neo** permite dictar una frase con revisión, escribir o empezar una conversación. R3 sigue activando únicamente el dictado opcional. **Por turnos** envía automáticamente el texto reconocido por Windows al OpenClaw del mini y lee la respuesta. **Probar directo** retransmite el audio por el mini a Google Live y requiere saldo del proveedor. B o cambiar de ventana corta el micrófono. El límite es de diez minutos. El mini puede conservar las consultas. Consulta la [guía de voz](LEEME.txt).

| Biblioteca | Archivos |
|:---|:---|
| [![Biblioteca de aplicaciones con cuadrícula de tres columnas](assets/library.webp)](assets/library.webp) | [![Carpeta Documentos con tamaños y acciones por archivo](assets/files.webp)](assets/files.webp) |
| Alterna lista y cuadrícula, oculta aplicaciones y ordena hasta seis favoritos. Inicio muestra los cuatro primeros. La barra ofrece los tres primeros cuando hay espacio y Windows entrega sus iconos. | Accede a las seis carpetas de inicio y a las unidades locales, con su espacio libre. Ordena por nombre, fecha o tamaño. En un USB o una tarjeta SD también puedes pegar, mover, crear y renombrar. |
| **Barra** | **Mezclador** |
| [![Ajustes con vista previa de la barra de escritorio](assets/bar-settings.webp)](assets/bar-settings.webp) | [![Volumen y silencio independientes de cuatro sesiones de audio](assets/mixer.webp)](assets/mixer.webp) |
| Decide si quieres ver Buscar, Teclado, Favoritos, Archivos, Música y Reloj. Al plegar la barra, las ventanas recuperan el espacio reservado. | Toca la batería y entra en Mezclador. Ajusta cada sesión en pasos de cinco puntos o toca su nombre para silenciarla. Al subir el volumen vuelve el sonido. Si cambias de salida, pulsa Actualizar. |

<details>
<summary><strong>Archivos paso a paso</strong> · Renombrar, mover una foto y copiar varios elementos</summary>

| Cambiar el nombre | Revisar el traslado |
|:---|:---|
| [![Costa norte seleccionado en el teclado con la extensión .jpg separada](assets/rename.webp)](assets/rename.webp) | [![Origen Documentos y destino Imágenes antes de mover Costa norte.jpg](assets/transfer.webp)](assets/transfer.webp) |
| El nombre está seleccionado. Escribe para sustituirlo o toca el campo para ir al final. La extensión se conserva. | En una carpeta vacía, toca **Pegar aquí** o pulsa **A**. Revisa las dos carpetas antes de confirmar. Cancelar es la primera opción. El panel no sobrescribe archivos. |
| **Elegir varios** | **Copiarlos de una vez** |
| [![Tres elementos marcados en la carpeta Documentos](assets/selecting.webp)](assets/selecting.webp) | [![Confirmación para copiar tres elementos de Documentos a Imágenes](assets/batch.webp)](assets/batch.webp) |
| Empieza con **Seleccionar varios**, en Acciones. Marca cada uno con un toque o con **A**. **X** abre lo que puedes hacer con ellos y **B** termina. | Elige **Copiar a…**, cambia de pestaña y pega. El panel comprueba todos los elementos antes de empezar. |
| **Buscar más abajo** | **Saber dónde está** |
| [![Filtro «costa» en Documentos, con un resultado y el botón Buscar en las subcarpetas](assets/deeper.webp)](assets/deeper.webp) | [![Seis resultados de «costa», cada uno con el nombre de su carpeta](assets/found.webp)](assets/found.webp) |
| Escribe parte del nombre con **Y**. Si no está en la carpeta, cierra el teclado con **B** y pulsa **X**, o toca **Buscar en las subcarpetas**. | Abre o copia un resultado desde la lista. Para cambiarlo, elige **Ir a su carpeta** en Acciones. |

</details>

Las imágenes y la [demo completa](https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Panel-0.14.1-demo.mp4) salen del [renderizador del panel](examples/preview.rs) con datos e iconos de ejemplo. El paisaje costero se dibuja en el propio programa. En la demo se simulan el dictado y los cambios de archivos, incluida la foto que pasa de «Costa norte.jpg» a «Cabo.jpg». En Windows se piden los iconos de las aplicaciones instaladas y las ventanas abiertas.

## Atajos

| Acción | Control |
|---|---|
| Mostrar u ocultar el panel | Ctrl + Mayús + F10 |
| Abrir o cerrar el teclado flotante | Ctrl + Mayús + F8 |
| Abrir Archivos durante el ensayo | Ctrl + Mayús + F7 |
| Cambiar de carpeta con la lista activa | Ctrl + Tab o ← / → |
| Alternar una y dos listas en la vista grande horizontal | F6 |
| Dictar una pregunta con el panel delante, si lo activas | Mantén R3 un segundo y suelta |
| Cerrar una de las dos pestañas de Archivos | Ctrl + W |
| Preparar una copia, un traslado o el pegado interno | Ctrl + C, Ctrl + X o Ctrl + V |
| Marcar varios elementos o todos los de la lista | Ctrl + Espacio o Ctrl + A |
| Enviar un elemento a la Papelera | Supr |
| Duplicar en la misma carpeta | Ctrl + Mayús + D |
| Renombrar un elemento editable | F2 |
| Abrir la vista previa y consultar los datos del archivo | Espacio o Ctrl + I |
| Volver a Inicio durante el ensayo | Ctrl + Mayús + F9, Alt + Tab o Win + D |
| Salir del ensayo desde el supervisor | Ctrl + Mayús + F11 |
| Cambiar de sección o de página | LB / RB o LT / RT |
| Buscar en Ventanas, Favoritos, Biblioteca o una carpeta | Ctrl + F |
| Abrir la bandeja desde el escritorio del ensayo o desde Ajustes | X o F2 |

Los atajos globales dependen de que estén libres. Si no se puede reservar el de salida, el ensayo no empieza.

## Qué sustituye el ensayo de escritorio

En **Ajustes → Probar escritorio** aparecen Inicio, favoritos, ventanas abiertas, barra, teclado, bandeja y Archivos. El acceso a «Explorador» y las carpetas de la biblioteca se resuelven dentro del panel. Desde **Ventanas → Acciones** elige la mitad izquierda o derecha, incluso en una ventana maximizada con marco. En vertical aparecen las mitades superior e inferior. Las aplicaciones y los archivos son reales.

Una ventana del panel tapa la barra de tareas de Windows y la barra del panel ocupa su sitio. Explorer sigue activo debajo. Si quieres verla, activa **Preferencias → Panel y barra → Ver la barra de Windows**. Al abrir un juego, el panel se oculta y el escritorio sigue ahí al salir.

| Estado del escritorio | Copia en curso |
|:---|:---|
| [![Escritorio de la cuenta, Explorer, bandeja y supervisor, con «Abrir al iniciar sesión» activado](assets/desktop-status.webp)](assets/desktop-status.webp) | [![Copia al 64 por ciento, con destino Imágenes y las opciones Volver y Cancelar copia](assets/copying.webp)](assets/copying.webp) |
| En **Ajustes → Estado del escritorio**, activa **Abrir al iniciar sesión** si quieres que el escritorio se abra solo. Explorer sigue a cargo de la sesión. **F5** repite la lectura y **Ctrl + Mayús + F11** sale. | **Volver** está seleccionado y no cancela la copia. El porcentaje se calcula con los bytes. Si copias varios elementos, cada uno cuenta por igual. Antes de dar por terminada una carpeta, el panel vuelve a comprobar el origen y el destino. |

**La bandeja tiene dos modos.** Con Explorer activo puedes consultar los botones visibles compatibles de Windows. El receptor alternativo solo se inicia bajo una configuración de escritorio específica y sin las dos ventanas del shell de Windows. Se ha probado la recepción de iconos entre dos procesos en un escritorio aislado. La prueba visual [Bandeja sin Explorer](BANDEJA.md) se [descarga aparte](https://github.com/josete734/legion-panel/releases/download/v0.14.1/Legion-Bandeja-0.14.1-win-x64.zip).

**Qué añade la 0.18.0.** En el escritorio alternativo puedes activar iconos compatibles, pedir su menú y ver avisos clásicos sin el texto del mensaje. Archivos admite lectura y copia desde unidades SMB compatibles que ya tengan letra. Quedan por validar la compatibilidad con aplicaciones reales y la recuperación ante fallos al iniciar sesión sin Explorer. Consulta los [límites de Archivos](LEEME.txt) y el [protocolo de recuperación](LABORATORIO.md).

**Conserva una vía de vuelta a Windows.** El paquete no cambia el shell de Windows ni crea servicios. Solo se abre al iniciar sesión si lo activas, con un acceso directo en tu carpeta Inicio que quitas desde el panel o desde Windows. Para apagar o reiniciar se usa el diálogo de Windows con Explorer y una confirmación propia en el escritorio alternativo supervisado. Guarda la [herramienta de rescate](RESCATE.md) por separado.

---

[Notas de la versión](https://github.com/josete734/legion-panel/releases/tag/v0.14.1) · [Compilar y probar](DESARROLLO.md) · [Guía completa](LEEME.txt) · [Avisos de tipografías e iconos](assets)

Proyecto independiente en español. No está afiliado a Lenovo ni a Microsoft.
