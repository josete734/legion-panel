# Legion Panel

Panel portátil en español para la Lenovo Legion Go original (8APU1) con Windows 11 x64. La [guía de uso](LEEME.txt) explica los controles y la retirada. La 0.5.0 está probada por SSH en la consola bloqueada. Falta la validación interactiva.

## Novedades de la 0.5.0

- **Ajustes → Probar escritorio** abre Favoritos con la barra activada para ese ensayo. El inicio de sesión permanece intacto. Ctrl + Mayús + F11 solicita la salida desde un proceso independiente. Ctrl + Mayús + F10 sigue abriendo y ocultando el panel.
- **Barra de escritorio** en Ajustes → Preferencias. Puedes reservar espacio al maximizar ventanas o dejarla flotante. Conserva el modo flotante si ya estaba activo en la 0.4.0. Al plegarla queda el reloj. Cada acceso tiene un botón nativo con nombre.
- **Ventanas**. La miniatura cambia a la aplicación. X, F2 o el título abren un menú para minimizar, maximizar, restaurar, actualizar o solicitar el cierre. Los juegos identificados tienen un menú reducido. Para cerrar se comprueba de nuevo el destino y se envía WM_CLOSE. La aplicación decide si necesita guardar.
- **Archivos**. X o los tres puntos muestran las acciones. Puedes crear carpetas, cambiar nombres conservando la extensión, copiar archivos, mover archivos y carpetas en la misma unidad y abrir documentos compatibles. Para pegar, elige primero la carpeta de destino. Se revisan origen y destino, se pide confirmación con «Cancelar» seleccionado y se rechazan las colisiones. No se borra ni se sobrescribe. La transferencia pendiente es interna y se descarta al ocultar el panel.
- **Movimiento**. La tarjeta conserva la imagen predominante al invertir la dirección. El sentido del desplazamiento distingue entrar en una carpeta de volver al nivel anterior. Las zonas de toque siguen la parte visible y se desactivan al quedar ocultas. La barra se pliega en 145 ms y se despliega en 185 ms. Se respeta la preferencia de Windows de reducir el movimiento.

## Qué sigue dependiendo de Explorer

La consola usa Windows 11 Pro, compilación 26300. Explorer conserva el escritorio de la cuenta, Inicio, su barra, la bandeja y la integración del sistema. Win, Alt+Tab y Win+E conservan su comportamiento. El panel delega en Windows las asociaciones y la localización de archivos. Usa Explorer para borrar, copiar carpetas completas o acceder a ubicaciones fuera de las seis carpetas conocidas. No hay un reemplazo completo de la shell en esta versión.

### Ensayo y recuperación

El [supervisor](src/recovery.rs) solo se usa durante «Probar escritorio» o al iniciar `legion-panel.exe --escritorio` desde una sesión interactiva sin elevar permisos. No instala servicios ni cambia el registro. Las preferencias de aspecto y mando son temporales durante el ensayo. Los archivos que se modifiquen y los favoritos que se guarden sí cambian.

1. El supervisor registra [un atajo independiente](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey). Si está ocupado, el ensayo no empieza. Mantiene el identificador de proceso del hijo y comprueba su respuesta cada tres segundos.
2. Con el atajo o tras unos 15 s sin respuesta, pide el cierre solo a la ventana de su hijo. Si sigue visible intenta minimizarla. No termina procesos a la fuerza. Salir del panel, pasar a un juego o fallar al arrancar también lleva a la comprobación del escritorio.
3. Comprueba [GetShellWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getshellwindow) y la ventana de la barra. Si faltan ambas y las exclusiones lo permiten, intenta abrir una vez el Explorer del directorio de Windows y espera hasta 10 s. Si solo aparece una, avisa. La presencia de dos ventanas no demuestra que Inicio funcione. Un fallo del propio supervisor o un ejecutable que falte al iniciar sesión requieren rescate independiente.

**Antes de sustituir el escritorio de la cuenta** hay que probar el recorrido completo en Windows Pro aislado, con una cuenta de ensayo y otra de rescate que siga usando Explorer. La [directiva por usuario CustomShell](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) existe en Pro. [Shell Launcher](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) ofrece opciones de recuperación en Enterprise, Education e IoT Enterprise. Ninguna directiva se aplica en el paquete.

- Primero, medir en un escritorio normal el área útil antes del ensayo, con la barra activa, al plegarla y al salir. Comprobar el resultado con una aplicación maximizada, con tacto y con el atajo físico. Una aceptación de AppBar por sí sola no prueba la reserva.
- En una VM desechable equivalente con [punto de control](https://learn.microsoft.com/en-us/windows-server/virtualization/hyper-v/checkpoints), comprobar el alcance individual de la directiva con [gpresult](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/gpresult). Probar arranque sin Explorer, salida, fallo, bloqueo, entrada a un juego, ejecutable ausente y fallo del supervisor. Simular la exclusión de vuelo sin ejecutar Cometa.
- Demostrar en cada caso la recuperación de un escritorio usable, la reversión de la directiva desde la cuenta de rescate y dos entradas con Inicio, barra y archivos, incluida una tras reiniciar la VM. Volver a una instantánea no sustituye esta prueba. Si algún caso falla, mantener Explorer en la cuenta habitual.

### Qué aporta el análisis de Smooth

- El [diseño de Smooth](https://github.com/fursonek/smooth/blob/main/docs/DESIGN.md) y su [integración con la barra](https://github.com/fursonek/smooth/blob/main/crates/platform/src/taskbar.rs) distinguen la sustitución visual de la barra y el proceso Explorer. Smooth guarda el estado antes de ocultarla, reserva espacio y usa un proceso de recuperación. Su [modo de prueba](https://github.com/fursonek/smooth) deja la barra de Windows visible. Legion Panel mantiene la barra de Windows disponible también durante el ensayo.
- La [implementación de miniaturas](https://github.com/fursonek/smooth/blob/main/crates/compose/src/thumbs.rs) incluye una vía privada de DWM. Aquí se conserva la [API documentada](https://learn.microsoft.com/en-us/windows/win32/dwm/thumbnail-ovw) y se muestra el icono si falla. Los [muelles de Smooth](https://github.com/fursonek/smooth/blob/main/crates/motion/src/lib.rs) y su [incidencia sobre tacto](https://github.com/fursonek/smooth/issues/241) orientaron la revisión de continuidad, foco y cancelación. La implementación, las pruebas y los recursos de Legion Panel son propios o están documentados en los avisos del paquete.
- La [barra](src/platform/dock.rs) es una ventana con transparencia por píxel mediante [UpdateLayeredWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow) y WS_EX_NOACTIVATE. Se coloca en el área de trabajo del monitor activo. Los huecos transparentes dejan pasar el puntero. En modo reservado negocia una [AppBar](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars). Mantiene su sitio mientras se abre el panel y lo libera al salir o al bloquearse la sesión. Si el área de trabajo no refleja la reserva tras dos segundos, vuelve a flotar. [ManagedShell de Cairo](https://github.com/cairoshell/ManagedShell/wiki/AppBar) también distingue la convivencia con Explorer de gestionar el área de trabajo como shell principal. Mientras está habilitada y el panel oculto comprueba la visibilidad cada 500 ms y las exclusiones cada dos segundos. Se apoya en [el estado de presentación](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ne-shellapi-query_user_notification_state), el marco de la ventana y el teclado. No lee XInput en segundo plano.
- [Archivos](src/files.rs) usa [carpetas conocidas](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath) y [selección de elementos](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems). Lee nombres y metadatos de la carpeta elegida en un trabajo cancelable. Examina hasta 2.048 entradas por carpeta, con 24 niveles, sin recorrer subcarpetas automáticamente. Se omiten unidades de red, puntos de reanálisis y elementos ocultos o del sistema. Algunas carpetas redirigidas o de OneDrive pueden quedar fuera. El historial de navegación desaparece al cerrar el panel.
- Las [operaciones locales](src/file_ops.rs) abren los directorios sin seguir puntos de reanálisis, comprueban los metadatos de la selección y vuelven a comprobar los permisos antes de escribir. [CopyFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-copyfileexw) permite cancelar y falla si el destino ya existe. [SetFileInformationByHandle](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle) mueve y renombra sin reemplazar. Una copia puede durar hasta dos minutos. Al perder el foco se solicita la cancelación. Conviene verificar el destino tras una interrupción.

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

La lógica portátil y todo el dibujo admiten `cargo test --locked --all-targets` en el Mac. Las pruebas compiladas para Windows necesitan ejecución nativa. Las dos entradas para macOS solo indican que la interfaz requiere Windows. [La vista previa](examples/preview.rs) genera en el Mac las mismas imágenes que verá la consola, a partir de una carpeta con escritorios, iconos y portadas de prueba. También monta un vídeo con `ffmpeg`. Para generar la demostración sin datos personales ni material externo, usa `cargo run --release --example preview -- --demo target/demo`. Lo que cuesta cada movimiento a 2560 × 1600 se mide con `cargo test --release --lib -- --ignored --nocapture time_to_draw`.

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

## Verificación de la 0.5.0

- En macOS pasaron 160 ejecuciones con `--include-ignored`, incluida la medición de dibujo. Se verificaron formato, Clippy para macOS y Windows y compilación cruzada sin actualizar dependencias.
- En la Legion, por SSH con la consola bloqueada, pasaron 187 ejecuciones con `--include-ignored --test-threads=1`. Fueron 140 de biblioteca, 19 del panel, 14 de práctica y 14 de integración. Ambos ejecutables comparten las 14 pruebas de plataforma. Se verificaron el ZIP y los ocho archivos extraídos mediante SHA-256.
- Se usaron archivos temporales para las operaciones, los conflictos y la cancelación. Los controles móviles y la superficie de la barra se ejercitaron con ventanas ocultas. El supervisor vio procesos de prueba reales que terminaban con y sin error, un arranque fallido y una ventana hija oculta que recibió el cierre al simular el mensaje del atajo. El estado de la shell y el arranque de rescate de Explorer fueron simulados. No se inició sesión con otra shell.
- En siete transiciones a 2560 × 1600 las medias sintéticas de dibujo fueron de 0,2 a 1,6 ms por fotograma. La [medición](src/stage.rs) toma el mejor tiempo de cada fotograma en cinco pasadas. No incluye construcción de la escena, composición de DWM, presentación ni latencia táctil. No acredita 144 Hz reales.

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
