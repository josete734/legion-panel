# Legion Panel

Panel de escritorio portátil en español para la Lenovo Legion Go original (8APU1) con Windows 11 x64. La guía de uso está en [LEEME.txt](LEEME.txt). La 0.3.2 se probó en pantalla. En la 0.4.0 queda pendiente la prueba interactiva, incluidos el mando y el tacto.

Se abre a petición sobre lo que haya en pantalla. Cinco islas negras flotan abajo (ventanas, favoritos, música, ajustes y reloj) y la elegida crece hasta ser una tarjeta. Con la opción «Barra flotante», al ocultarlo quedan accesos plegables sobre la barra de Windows. Al salir desaparecen.

## Novedades de la 0.4.0

- **Barra opcional** en Ajustes → Preferencias. Los iconos de los tres primeros favoritos aparecen cuando hay sitio y Windows proporciona las imágenes. Abre una aplicación o recupera su ventana. Si hay varias, deja elegir. La flecha reduce la barra a un reloj. La preferencia queda apagada al actualizar desde la 0.3.2.
- **Archivos** en Ventanas y Favoritos. Seis carpetas conocidas, paginación, filtro local por palabras y navegación con memoria de la selección. A sobre un archivo lo localiza en Explorer. X abre la carpeta actual o borra la búsqueda. B vuelve. Y abre el teclado si hay contenido. El acceso directo al gestor de Windows se llama «Explorador».
- **Tacto y movimiento**. Deslizar una fila cambia de página. Al superar la tolerancia de un toque se cancela la pulsación original. La rueda permite avanzar sin volver al principio. Transiciones más cortas, confirmación visual al soltar y movimiento reducido según Windows.

## Hasta dónde sustituye a Windows

La Legion probada usa Windows 11 Pro, compilación 26300. El panel cubre el cambio de ventanas, accesos, música, controles frecuentes y navegación local. Explorer conserva Inicio, la bandeja del sistema, notificaciones, escritorios virtuales, asociaciones y operaciones con archivos. El panel no se registra como shell, no cambia el inicio de sesión ni interfiere con Win, Alt+Tab o Win+E. Ambos programas se ejecutan sin elevar permisos.

### Qué aporta el análisis de Smooth

- El [diseño de Smooth](https://github.com/fursonek/smooth/blob/main/docs/DESIGN.md) y su [integración con la barra](https://github.com/fursonek/smooth/blob/main/crates/platform/src/taskbar.rs) distinguen la sustitución visual de la barra y el proceso Explorer. Smooth guarda el estado antes de ocultarla, reserva espacio y usa un proceso de recuperación. Su [modo de prueba](https://github.com/fursonek/smooth) deja la barra de Windows visible. En Legion Panel la convivencia es permanente. Si se fuerza el cierre del panel, Explorer sigue disponible.
- La [implementación de miniaturas](https://github.com/fursonek/smooth/blob/main/crates/compose/src/thumbs.rs) incluye una vía privada de DWM. Aquí se conserva la [API documentada](https://learn.microsoft.com/en-us/windows/win32/dwm/thumbnail-ovw) y se muestra el icono si falla. Los [muelles de Smooth](https://github.com/fursonek/smooth/blob/main/crates/motion/src/lib.rs) y su [incidencia sobre tacto](https://github.com/fursonek/smooth/issues/241) orientaron la revisión de continuidad, foco y cancelación. La implementación, las pruebas y los recursos de Legion Panel son propios o están documentados en los avisos del paquete.
- La [barra](src/platform/dock.rs) es una ventana con transparencia por píxel mediante [UpdateLayeredWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow) y WS_EX_NOACTIVATE. Se coloca en el área de trabajo del monitor activo. Los huecos transparentes dejan pasar el puntero. Puede tapar controles inferiores, por eso se pliega. Una [AppBar](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars) podría reservar espacio, pero reduciría la altura de todas las ventanas maximizadas. Mientras está habilitada y el panel oculto comprueba la visibilidad cada 500 ms y las exclusiones cada dos segundos. Se apoya en [el estado de presentación](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ne-shellapi-query_user_notification_state), el marco de la ventana y el teclado. No lee XInput en segundo plano.
- [Archivos](src/files.rs) usa [carpetas conocidas](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath) y [selección de elementos](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems). Lee nombres y metadatos de la carpeta elegida en un trabajo cancelable. Examina hasta 2.048 entradas por carpeta, con 24 niveles, sin recorrer subcarpetas automáticamente. Se omiten unidades de red, puntos de reanálisis y elementos ocultos o del sistema. Algunas carpetas redirigidas o de OneDrive pueden quedar fuera. El historial de navegación desaparece al cerrar el panel.
- Para cambiar todo el entorno de sesión existe la [directiva CustomShell por usuario](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell), disponible en Pro. [Shell Launcher](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) está orientado a equipos dedicados y requiere Enterprise, Education o IoT Enterprise. Con una aplicación que se puede ocultar, que sale al abrir juegos y que cede las operaciones de archivos a Explorer, convertirla en el único entorno dejaría al usuario sin un escritorio fiable. Ninguna de esas directivas se configura aquí.

## Primera toma de contacto

El ZIP contiene dos programas nativos. Comparten la lectura de XInput, el dibujo, la distribución de los controles y un bloqueo de instancia que impide usarlos a la vez. Ninguno necesita instalación.

1. **Practicar.exe** permite observar los dos sticks, los gatillos y los botones. En Tacto se marcan las seis tarjetas y los cuatro botones laterales, con el dedo o con el ratón. Y abre la ayuda y mantener B durante 1,2 segundos cierra la práctica. También se cierra al perder el foco. Su bucle de eventos solo trabaja con el estado de prueba en memoria y los controles de su ventana. Las asignaciones externas de Steam, Windows y Legion Space siguen activas.
2. **legion-panel.exe** gestiona ventanas, accesos, reproducción, brillo y volumen. LB y RB cambian de sección y LT y RT de página. En el catálogo X inicia la edición de favoritos. A o un toque modifica la lista provisional. Si está llena puedes elegir qué entrada sustituir. X guarda y B descarta. El panel conserva los favoritos anteriores si falla la escritura.

## Apertura del panel

Con Cometa cerrada, comprueba el SHA-256 del ZIP, extrae el paquete completo en una carpeta nueva y verifica su contenido antes de abrir `legion-panel.exe`. Toca el reloj para consultar cómo encender y conectar los mandos. El atajo de la aplicación en ejecución es **Ctrl + Mayús + F10**. Asignar esa combinación a Y1 exige configurar un perfil aparte en Legion Space. También se puede volver a abrir el ejecutable. «Salir del panel» cierra la instancia y libera el atajo.

En Windows se mantiene Explorer. La aplicación no instala servicios, no sustituye el escritorio y no se inicia sola. Consume eventos de XInput en primer plano y conserva en memoria, solo mientras está abierta, los títulos de las ventanas y la copia de la pantalla que usa como fondo. Guarda en disco las preferencias y los favoritos. La búsqueda funciona sobre los accesos conocidos y las aplicaciones del menú Inicio, que se lee de nuevo cada vez que se abre el panel. La lupa y el botón Y piden a Windows el teclado táctil. La tarjeta sube para que no la tape y enseña los tres mejores resultados. Mientras el teclado está fuera el mando es suyo y el panel solo atiende a B, que lo cierra. Al ocultarse, y fuera de la búsqueda, el panel lo quita, porque taparía las islas. Se dejan fuera las herramientas internas de Windows, los documentos, los enlaces, los desinstaladores y Cometa.

## Construcción

El paquete de prueba se genera desde macOS en Apple Silicon con Rust estable, el destino `x86_64-pc-windows-gnullvm` y LLVM-MinGW. El script de preparación añade el destino al toolchain activo y descarga el compilador en `target/tools`. Verifica su SHA-256 antes de extraerlo. La ejecución normal compila sin actualizar paquetes de Cargo.

```sh
./scripts/windows.sh --prepare
./scripts/windows.sh
```

El resultado queda en `dist`. El paquete contiene ambos ejecutables, la guía, dos scripts opcionales, avisos de terceros y un manifiesto de integridad. Los ejecutables piden un procesador con AVX2 (`x86-64-v3`), como el de la consola. No están firmados. No se debe instalar un certificado ni desactivar las protecciones de Windows para probarlos.

Para desarrollar en Windows x64, desde el entorno de compilación de Visual Studio con Windows SDK y `rc.exe` en la ruta, se prevé la siguiente secuencia. La ruta MSVC queda pendiente de prueba.

```powershell
cargo test --locked --all-targets
cargo build --locked --release
```

La lógica portátil y todo el dibujo admiten `cargo test --locked --all-targets` en el Mac. Las pruebas compiladas para Windows necesitan ejecución nativa. Las dos entradas para macOS solo indican que la interfaz requiere Windows. [La vista previa](examples/preview.rs) genera en el Mac las mismas imágenes que verá la consola, a partir de una carpeta con escritorios, iconos y portadas de prueba. También monta un vídeo con `ffmpeg`. Lo que cuesta cada movimiento a 2560 × 1600 se mide con `cargo test --release --lib -- --ignored --nocapture time_to_draw`.

## Diseño

- [Contenido](src/ui.rs) convierte el estado en islas, textos y zonas de toque. No conoce Windows: las pruebas, la vista previa y la consola pasan por el mismo código. [Geometría](src/layout.rs) mide en unidades de unos 10 mm para la pantalla interna, en horizontal y vertical. Al cambiar de monitor el cálculo físico se mantiene aproximado.
- [Dibujo](src/canvas.rs) por software con bordes suavizados, sombras y las tipografías incluidas. No depende de las fuentes de Windows ni de la gráfica. [Animación](src/stage.rs) mueve las islas con muelles calculados a partir del reloj: un fotograma tardío cae donde debe y un gesto a medias cambia de rumbo sin saltos. Solo se repinta lo que cambia.
- [Entrada](src/input.rs) convierte cuatro ranuras XInput en una sola secuencia de acciones. Después de abrir, cambiar de modalidad o reconectar exige 120 ms en reposo. A y B actúan al soltar. Solo hay repetición de dirección. Los gatillos requieren una presión de al menos 160 sobre 255 y un retorno a 30 o menos. Una combinación con otro control anula el gesto. Una pausa de 400 ms entre lecturas invalida la pulsación pendiente.
- [Navegación](src/panel.rs) guarda posición por página y una pila de vistas.
- [Ventana](src/platform/view.rs) copia la imagen terminada a la pantalla. Dentro del panel cada zona de toque es un botón nativo con nombre, para el dedo y para Narrador. Las miniaturas en vivo las pone DWM encima cuando la tarjeta se detiene. En alto contraste usa los colores de Windows y sin animaciones todo aparece en su sitio.
- [Integración](src/platform/shell.rs) gestiona apertura, pérdida de foco, apagado de pantalla, bloqueo y suspensión. La pérdida de foco invalida las órdenes pendientes incluso si se recupera el foco. El brillo y la reproducción caducan a los cuatro segundos. Se comprueba de nuevo el permiso antes de actuar. Una orden ya entregada no siempre se puede cancelar.
- [Escritorio](src/desktop.rs) filtra ventanas, valida destino y comprueba la presencia de Cometa. [Accesos](src/launch.rs) limita el lanzamiento a destinos conocidos y entradas del menú Inicio, que se abren como desde allí, con sus opciones. [Música](src/media.rs) lee lo que otros reproductores comunican a Windows. El programa no escribe ni envía texto a T3, al navegador o a otras ventanas.
- La interfaz se ha preparado para el [modelo 8APU1 de Lenovo](https://download.lenovo.com/pccbbs/pubs/legion_go_8apu1/user_guide/es/index.html). Se usa la API pública de [XInput](https://learn.microsoft.com/en-us/windows/win32/xinput/getting-started-with-xinput), sin emular mandos ni cambiar firmware.

[Práctica](src/practice.rs) recibe las mismas muestras de XInput que el panel. El [bucle de práctica](src/platform/practice.rs) no crea el controlador del escritorio. Los [recorridos simulados](tests/flows.rs) cubren la desconexión, las páginas incompletas, la edición de favoritos, la ayuda y las salidas accidentales.

Las tipografías [Inter](https://rsms.me/inter/) y los iconos de [Lucide](https://lucide.dev) y [Phosphor](https://phosphoricons.com) van dentro de los ejecutables, reducidos a los caracteres que se usan. Sus licencias están en `assets`.

## Verificación de la 0.4.0

- En macOS pasaron 135 pruebas. El formato y Clippy se comprobaron para la compilación local y la de Windows. La compilación no necesitó actualizar paquetes.
- En la Legion, por SSH y con la consola bloqueada, pasaron 148 ejecuciones automáticas (118 de biblioteca, 8 en cada ejecutable y 14 de integración). Los dos ejecutables comparten las ocho pruebas de plataforma.
- Dos comprobaciones nativas adicionales localizaron las seis carpetas conocidas sin listar su contenido y actualizaron tres veces la superficie de la barra sin mostrarla. Se verificaron el ZIP y los ocho archivos extraídos. No se inició el panel interactivo.
- En la medición sintética de siete transiciones a 2560 × 1600, el tiempo medio de dibujo por fotograma osciló entre 0,2 y 1,6 ms. La [prueba](src/stage.rs) toma el mejor tiempo de cada fotograma en cinco pasadas. No incluye la construcción de la escena, la presentación en pantalla ni la latencia táctil. Queda por medir la fluidez real.

## Prueba física pendiente

| Recorrido | Resultado que se debe comprobar |
|---|---|
| Práctica con la consola en ambas orientaciones | Alcanzar las diez zonas con los pulgares, comprobar ambos sticks, los dos gatillos y salir con B |
| Abrir y cerrar sobre el escritorio, una ventana maximizada y un vídeo | El fondo no parpadea ni salta. Las islas crecen sin tirones a 144 Hz |
| Mandos acoplados, separados, uno retirado y reconexión con A pulsado | Sin pulsaciones heredadas, ayuda accesible y salida táctil en todos los casos |
| Alternar T3 y dos ventanas de Edge, cerrar un destino y minimizar otro | Se conserva el borrador y no hay acciones sobre otra ventana. Las miniaturas aparecen en su hueco |
| Búsqueda con la lupa, con Y y con Legion L + B, con espacios, Tab y Narrador | El teclado táctil sale y los resultados quedan a la vista. Con el mando se escribe sin mover el panel, LB y RB cambian de resultado, Menú lo abre y B cierra el teclado. Al ocultar el panel el teclado se va con él, y si ya estaba fuera al abrirlo, se quita. Revisar lectura, foco y legibilidad |
| Abrir T3, una aplicación de la Tienda, una de escritorio y un juego de Steam desde «Todas las aplicaciones» | La lista coincide con Inicio. T3 conserva sus opciones táctiles. El juego pide confirmación y cierra el panel |
| Música en Spotify y en Edge, con y sin portada | Título, portada, tiempo y órdenes corresponden al reproductor que suena |
| Volumen con auriculares, brillo interno, ahorro de energía y dock | Se refleja el nivel efectivo o se ofrece el ajuste de Windows |
| Bloquear, suspender y reanudar diez veces | No reaparecen órdenes antiguas. Se puede volver a abrir |
| Probar 60 y 144 Hz, 150–225 %, 1280 × 800 y 2560 × 1600 | Medir 100 aperturas en caliente por frecuencia y 20 toques por control. Objetivos de p95 ≤150 ms y 19 aciertos de 20 |
| Activar la barra y plegarla, cambiar de favorito y volver | Mantiene el foco de la app hasta confirmar. Verificar los huecos, el giro, el teclado, la pantalla completa y el bloqueo |
| Explorar una carpeta con varias páginas, filtrar, volver y abrir en Explorer | Una sola acción al soltar. El archivo queda seleccionado. B conserva la selección del padre |
| Deslizar sobre una aplicación y volver al punto inicial | El arrastre cancelado nunca abre la aplicación |
| Comprobar el proceso oculto y salir del todo | Sin sondeo de mando en segundo plano. Verificar memoria, CPU, ausencia de bloqueo de suspensión y liberación del atajo |

**Dron.** No ejecutar junto con Cometa, ni siquiera en modo demo. El bloqueo preventivo cubre los nombres de proceso conocidos y el mutex de sesión. Con la barra apagada el programa oculto no vigila procesos. El sondeo de la barra opcional tampoco garantiza aislamiento. Sal del panel y restaura el perfil de fábrica o de vuelo antes de iniciar Cometa. Ensaya exclusiones solo con simulaciones, sin conectar aeronaves.
