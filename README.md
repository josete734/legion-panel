# Legion Panel

Panel portátil en español para la Lenovo Legion Go original (8APU1) con Windows 11 x64. La [guía de uso](LEEME.txt) explica los controles y la retirada. La 0.12.0 se ha preparado en el Mac. La última versión probada en la Legion es la 0.6.1, por SSH con la consola bloqueada. Falta la validación interactiva.

## Novedades de la 0.12.0

- **[Biblioteca](src/library.rs)**. Se abre desde Inicio o con X en Favoritos. El botón junto a la lupa, X o F2 abre Personalizar. La cuadrícula tiene nueve posiciones y la lista siete. Se puede ordenar por nombre, poner los favoritos primero o conservar un orden manual. Al buscar se mantiene la relevancia de los resultados.
- **Organización**. En «Mostrar y ordenar apps», A alterna la visibilidad y la flecha o Y coloca la aplicación al principio. X guarda y B descarta. Ocultar afecta a la biblioteca y su búsqueda. Se puede mostrar todo desde el menú incluso si la lista quedó vacía. Los seis favoritos son independientes. Los cambios explícitos persisten también en el ensayo. El archivo `%LOCALAPPDATA%\LegionPanel\library.txt` contiene opciones e identificadores del catálogo y se reemplaza después de completar la escritura. No aporta destinos de ejecución.
- **[Iconos](src/platform/icons.rs)**. El panel solicita los favoritos y la página visible. Prueba la entrada de Inicio a 256, 64 y 32 píxeles y puede recurrir al ejecutable del catálogo. En la bandeja, solo se asigna una imagen del catálogo si coincide el nombre completo sin ambigüedad. La imagen es orientativa y no reproduce contadores. El destino de cada acción se comprueba por separado.
- **[Archivos](src/files.rs)**. Se piden a Windows iconos de carpeta y de tipos de archivo conocidos mediante [SHGetFileInfoW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow) y `SHGFI_USEFILEATTRIBUTES`. Se usa un nombre ficticio con una extensión de la lista admitida. No se piden miniaturas. Las unidades y los formatos restantes mantienen sus símbolos.

## Novedades de la 0.11.0

- **Escritorio**. Hora y fecha, cuatro favoritos y una fila de navegación sobre un fondo dibujado en Rust. Con Inicio en primer plano la [barra](src/dock.rs) se limita a Música, Bandeja, Ayuda y plegado. Al pasar a una aplicación vuelven los accesos y las ventanas. Los botones no cambian de sitio durante una pulsación. Al abrir el panel desde Inicio se reutiliza el fondo limpio sin capturar el escritorio.
- **Temas**. En Ajustes → Preferencias, el icono de imagen, X o F2 alternan Automático, Cobalto, Jade, Ámbar y Grafito. Cambian el fondo y los acentos del panel. En el modo automático se elige el color según la hora local. Se admiten las preferencias anteriores. El ensayo sigue sin guardar cambios de tema y se respetan los colores de alto contraste.
- **Bandeja**. Un solo grupo reúne red, Bluetooth, batería y salida de audio. Volumen y brillo admiten ajustes de cinco puntos con la cruceta y dos botones de toque por fila. A alterna el silencio o abre Pantalla, según la fila. La lista de Explorer usa iniciales para las aplicaciones y símbolos para las acciones del sistema. El [visor independiente](BANDEJA.md) distingue registros visibles, ocultos y sin imagen.
- **Archivos**. Las seis ubicaciones comparten una lista. Los nombres largos conservan su final y el botón accesible usa el nombre completo. El pie muestra la ruta o el aviso prioritario y permite cambiar entre Nombre, Recientes y Tamaño. Con mando se hace desde Acciones → Cambiar orden. Se conserva el elemento seleccionado, incluso si hay filtro o cambia de página. Las fechas son UTC. Se mantiene la lectura protegida de las unidades.
- **Criterio visual**. De [Smooth](https://x.com/vexkern/status/2136475774941036771) se tomó la economía de controles, de [Lutz](https://x.com/lutzvis/status/2136499992290578812) el tratamiento de la luz y de la [guía de materiales de Apple](https://developer.apple.com/design/human-interface-guidelines/materials) la separación entre contenido y navegación. Se aplica un reflejo calculado con el color medio del fondo sobre superficies opacas. No se incluyen imágenes, código ni vídeos de esas referencias.

## Novedades de la 0.10.0

- **[Inicio](src/home.rs) personalizado**. Los cuatro primeros favoritos aparecen encima de los accesos del escritorio, en una fila horizontal o en dos columnas en vertical. Cada [tarjeta](src/home_cards.rs) toma color del icono y conserva su sitio mientras Windows lo carga. El punto indica una ventana detectada en la última lectura de la barra desplegada. Se compara el nombre del ejecutable, sin usar títulos. Algunos accesos carecen de ejecutable identificable. Al tocar se comprueba de nuevo el destino, se elige entre varias ventanas si hace falta y se sigue pidiendo confirmación para juegos.
- **Orden de los favoritos**. En Favoritos → Todas las aplicaciones → lápiz, el número indica el puesto. La flecha de la derecha, Y o F1 pasa un favorito al principio. X guarda la lista de hasta seis aplicaciones. B descarta el borrador. La barra aprovecha las tres primeras posiciones cuando hay iconos y espacio.
- **Mando y teclado**. Izquierda y derecha recorren una fila sin pasar por Salir. Arriba y abajo buscan el control más cercano de la siguiente fila. Tab y Mayús + Tab, LB y RB permiten llegar a todos. Fin enfoca la salida. Desde Inicio, X o F2 abre la bandeja e Y o F1 abre la ayuda. Inicio recuerda el último acceso enfocado mientras dura el ensayo y descarta la selección al bloquear. Si el favorito desaparece, el foco vuelve al menú Favoritos.
- **Paisaje y movimiento**. El amanecer, el día, el atardecer y la noche se alternan a las 6, 10, 18 y 21 h locales. Se conserva un paisaje en memoria. Al mover el foco, el icono se eleva y vuelve en 165 ms. Se reutilizan sus píxeles durante la animación. Se respetan el alto contraste y el movimiento reducido.
- **Rescate**. El supervisor comprueba que [el escritorio recibe la entrada del usuario](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getuserobjectinformationw) antes y después de buscar las ventanas y antes de intentar abrir Explorer. El escritorio temporal de Bandeja queda excluido del rescate. El paquete conserva el inicio de sesión habitual.

## Novedades de la 0.9.0

- **[Bandeja sin Explorer](BANDEJA.md)**. Un programa independiente recibe los iconos que un segundo proceso registra en un escritorio Win32 temporal, sin activar ese escritorio. La prueba se inicia con `Bandeja.exe ver`. El visor muestra los siete pasos y el número de iconos visibles. Las transiciones duran 160 ms y se omiten cuando Windows desactiva la animación.
- **Compatibilidad con otros clientes**. El modo `observar` muestra durante 30 segundos los dibujos de aplicaciones de prueba que se inicien expresamente en ese escritorio. La ventana es de solo lectura y no muestra nombres, rutas ni mensajes. La instancia normal del panel conserva su integración anterior con Explorer.
- **Rescate independiente**. Se exige que la barra normal de Explorer siga identificada y responda incluso mientras el nuevo receptor está creado y todavía no procesa mensajes. El receptor se distribuye aparte de los tres ejecutables de uso diario. No usa máquina virtual, elevación, reinicio ni cambios de directiva.
- **Estado de la prueba**. Hay una [simulación portable](src/tray_lab.rs) y una [prueba nativa](src/tray_native.rs). Solo la segunda mide el intercambio real con Windows. La recuperación de la cuenta y la compatibilidad con aplicaciones instaladas se evalúan por separado.

## Novedades de la 0.8.0

- **Bandeja del sistema**. Toca la batería de la barra o pulsa X o F2 en Ajustes. Las cuatro tarjetas muestran el tipo de enlace local, el estado de Bluetooth, la batería con la autonomía que facilite Windows y la salida de audio. Abren la [página de configuración](https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-settings) correspondiente. El volumen y el silencio se controlan directamente desde el panel. B vuelve a Ajustes.
- **Indicadores de la barra**. Cuando hay espacio se ven la red y el volumen. Los cambios de estado conservan las zonas de toque. La [lectura de red](src/network.rs) omite los adaptadores virtuales, da prioridad a Ethernet y después a Wi-Fi y no contacta con Internet. Si Windows no facilita el estado de un dispositivo se ofrece ir a sus ajustes.
- **Acceso desde Windows**. En modo normal el panel registra [su propio icono](src/platform/notification.rs) con [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw). Permite abrir la bandeja y ofrece un menú para abrir el panel o salir. Puede estar en el desplegable. Al recibir `TaskbarCreated` vuelve a registrarse con hasta tres reintentos si Explorer tarda en responder. Práctica y el ensayo de escritorio omiten este registro.
- **Iconos de Windows**. Al abrir la lista o actualizarla, un [hilo de UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading) busca en la barra principal hasta 24 botones visibles que admitan la acción principal. Se muestran de seis en seis, con un símbolo por tipo y un nombre breve. Se omiten entradas ambiguas. Al elegir una, [se vuelven a verificar](src/area.rs) Explorer, la identidad y el texto del botón. Se descartan cambios y se evitan reintentos sobre aplicaciones. La lista se libera al salir de la vista.
- **[Prueba de bandeja](LABORATORIO.md)**. En la VM, `Laboratorio.exe bandeja` mide qué controles ofrece Explorer sin activarlos. El informe local opcional solo incluye recuentos por tipo junto a los estados del escritorio.

## Novedades de la 0.7.0

- **Aplicaciones abiertas en la barra del ensayo**. Junto a los favoritos aparecen hasta tres ventanas, según el espacio disponible. Una raya identifica la activa y un punto marca las demás. Si abres una cuarta, la activa tiene prioridad y las otras conservan su orden. La [selección de ventanas](src/running.rs) omite los juegos reconocidos y las aplicaciones que ya tienen un favorito visible. En vertical pueden reaparecer como ventanas cuando el favorito no cabe.
- **Cambio directo de ventana**. La barra desplegada consulta las ventanas en segundo plano cada 1,5 segundos, sin leer sus títulos. Terminada la pulsación comprueba de nuevo la ventana, el proceso y la sesión antes de activarla. Al tocar un acceso, la marca de foco cambia en 145 ms solo si Windows ha cambiado el primer plano y las zonas de toque siguen en su sitio. Se omite la transición en alto contraste y con movimiento reducido. Al bloquear la sesión se descarta la lista. Para elegir por título usa Ventanas.
- **Copiar carpetas**. Desde una carpeta conocida o la vista de una unidad, abre «Copiar a…», elige un destino en una de las seis carpetas conocidas y confirma «Pegar aquí». Se incluyen carpetas vacías. La copia se cancela si encuentra elementos ocultos, del sistema, enlaces o nombres no válidos. Admite 2.048 elementos en el árbol, 24 niveles contando el destino y dos minutos. Una copia interrumpida puede dejar una carpeta «Copia incompleta» en el destino. Revísala antes de borrarla. El panel nunca mezcla dos carpetas.
- **[Laboratorio de recuperación](LABORATORIO.md)**. Se distribuye por separado para el invitado de Hyper-V. Comprueba en dos muestras la identidad y respuesta de las ventanas, el supervisor y la interfaz configurada. Distingue la vuelta temporal a Explorer de la reversión de la directiva. El informe local es opcional. Los resultados se deben contrastar con las pruebas interactivas.

## Novedades de la 0.6.1

- **Comprobar el escritorio sin modificarlo**. `Escritorio.exe --comprobar` devuelve un código de salida. Comprueba que las dos ventanas pertenecen al Explorer del sistema en la sesión actual, que siguen existiendo tras comprobarlas y que responden. No lanza programas, no registra atajos ni abre avisos.
- **Recuperación ante un cuelgue**. Si la ventana principal del panel está oculta, el supervisor también reconoce Inicio y la barra. Una pantalla sin área útil durante diez segundos lleva a la salida del ensayo. El tiempo con la sesión bloqueada queda fuera de esa cuenta.
- **Sesión bloqueada**. Una reconexión no implica que Windows esté desbloqueado. Antes de abrir y al reconectar se consulta [el estado de la sesión](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/ns-wtsapi32-wtsinfoex_level1_w). Si Windows no permite verificarlo, el panel no se muestra. La comprobación no guarda datos de la cuenta.

## Escritorio y archivos desde la 0.6.0

- **Ajustes → Probar escritorio** y **Escritorio.exe** abren [Inicio](src/home.rs) con un paisaje dibujado en la propia consola, reloj, fecha y cuatro accesos. Inicio en la barra y Ctrl + Mayús + F9 lo traen al frente. B o Esc vuelve a dejar las ventanas delante. Los botones tienen nombres accesibles y el mando solo se lee en primer plano.
- **Salida independiente** con Ctrl + Mayús + F11. El supervisor puede funcionar aunque falte el panel. El panel vigila la continuidad del supervisor. El inicio de sesión permanece intacto. Ctrl + Mayús + F10 abre y oculta el panel.
- **Unidades y tarjetas SD** en la portada de Archivos, también con X o F2. La vista por unidad permite navegar, abrir documentos compatibles y copiar archivos a las seis carpetas conocidas. Las operaciones que escriben en la unidad quedan desactivadas desde esa vista. Las aplicaciones externas pueden guardar cambios al abrir un documento. Durante el ensayo, Documentos y Descargas abren el navegador interno.
- **Barra de escritorio** en Ajustes → Preferencias. Puedes reservar espacio al maximizar ventanas o dejarla flotante. Conserva el modo flotante si ya estaba activo en la 0.4.0. Al plegarla queda el reloj. Cada acceso tiene un botón nativo con nombre.
- **Ventanas**. La miniatura cambia a la aplicación. X, F2 o el título abren un menú para minimizar, maximizar, restaurar, actualizar o solicitar el cierre. Los juegos identificados tienen un menú reducido. Para cerrar se comprueba de nuevo el destino y se envía WM_CLOSE. La aplicación decide si necesita guardar.
- **Archivos**. X o los tres puntos muestran las acciones. Puedes crear carpetas, cambiar nombres conservando la extensión, copiar archivos, mover archivos y carpetas en la misma unidad y abrir documentos compatibles. Para pegar, elige primero la carpeta de destino. Se revisan origen y destino, se pide confirmación con «Cancelar» seleccionado y se rechazan las colisiones. No se borra ni se sobrescribe. La transferencia pendiente es interna y se descarta al ocultar el panel.
- **Movimiento**. En Inicio el icono enfocado se eleva y vuelve a su sitio en 165 ms. Texto, marco y superficie táctil permanecen fijos. El movimiento se cancela al perder el foco y se omite con alto contraste o movimiento reducido. La tarjeta conserva la imagen predominante al invertir la dirección. El sentido del desplazamiento distingue entrar en una carpeta de volver al nivel anterior. Las zonas de toque siguen la parte visible y se desactivan al quedar ocultas. La barra se pliega en 145 ms y se despliega en 185 ms. Se respeta la preferencia de Windows de reducir el movimiento.

## Qué sigue dependiendo de Explorer

La consola usa Windows 11 Pro, compilación 26300. Explorer conserva el escritorio de la cuenta, Inicio, su barra, la bandeja y la integración del sistema. Win, Alt+Tab y Win+E conservan su comportamiento. El panel delega en Windows las asociaciones y la localización de archivos. Usa Explorer para borrar, combinar carpetas, escribir fuera de las seis carpetas conocidas o acceder a ubicaciones de red. El panel no aloja los [iconos del área de notificación](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar). No hay un reemplazo completo de la shell en esta versión.

### Acceso a los iconos de otras aplicaciones

Las lecturas de dispositivos y el control del volumen usan API de Windows independientes de la barra de Explorer. El acceso a iconos de otras aplicaciones depende de los controles que Explorer expone en cada versión. [Microsoft describe las limitaciones de enumeración](https://devblogs.microsoft.com/oldnewthing/20250929-00/?p=111637). La lista no reconstruye los iconos ocultos, sus menús ni su historial. Si está disponible, «Iconos ocultos» solicita abrir el desplegable de Windows.

El panel de uso diario no crea una ventana `Shell_TrayWnd` propia. El [rescate](src/rescue.rs) utiliza esa clase para comprobar la barra de Explorer. Si encontrara una imitación sin el escritorio original, detectaría un estado parcial que impide la recuperación automática. La prueba de arranque sin Explorer y la de compatibilidad de sus botones se evalúan por separado.

### Cómo recibe los iconos el programa de prueba

1. [Smooth](https://github.com/fursonek/smooth/blob/main/crates/platform/src/tray.rs) y [ManagedShell](https://github.com/cairoshell/ManagedShell/blob/master/src/ManagedShell.WindowsTray/TrayService.cs) ilustran cómo una barra alternativa recibe registros y coordina su posición respecto a Explorer. En Legion Panel la ventana receptora solo se crea en otro [escritorio Win32](https://learn.microsoft.com/en-us/windows/win32/winstation/desktops), comprobado mediante su nombre y `UOI_IO`. Se evita competir por la primera posición en la sesión habitual, reenviar solicitudes a Explorer o difundir `TaskbarCreated`.
2. El [emisor de prueba](src/tray_sender.rs) utiliza [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw) y verifica el identificador, la selección y las coordenadas del [formato de respuesta v4](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw). Una señal con tiempo máximo coordina el arranque. Solo se envía una respuesta fija a la ventana oculta del proceso propio, identificado por su manejador y PID.
3. El [analizador](src/tray_wire.rs) interpreta los bytes solo mientras el mensaje [WM_COPYDATA](https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-copydata) está en vigor. Las [mediciones de TrayMirror para 26300](https://github.com/NemoKing1210/TrayMirror/blob/47a22d174b7019fcb048ac14bc2d446d6f493d40/spikes/s1/dump/Layout.h) y la [prueba de LiberNT](https://github.com/LiberNT/LiberNT/blob/e11ae00b9bf41ff9fdf6fa5d9e7a111b4102ea94/modules/rostests/apitests/shell32/ShellNotifyIconData.c) describen una carga de 1.484 bytes, con una estructura interna de 956 y manejadores de 32 bits. Se rechazan los demás tamaños. Se ignoran los globos y la ruta final de la aplicación. Es un formato privado que Microsoft puede cambiar.
4. El [registro](src/tray_host.rs) distingue GUID y pareja de ventana e identificador. Mantiene el orden, la máscara de visibilidad y las imágenes que no cambian. Omite registros caducados y rechaza duplicados o cambios de propietario. El [dibujo](src/tray_image.rs) usa [DrawIconEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-drawiconex) sobre negro y blanco para obtener píxeles de 48 × 48 con alfa premultiplicado. Nunca conserva ni destruye el icono del emisor.
5. [La herramienta](scripts/package.py) comprueba en las importaciones de los ejecutables que solo Bandeja puede crear el escritorio temporal o asociarle un hilo. El receptor no conmuta el escritorio visible, no lee memoria de procesos y no emite pulsaciones de teclado ni ratón.

### Ensayo y recuperación

El [supervisor](src/recovery.rs) es un ejecutable independiente, `Escritorio.exe`. Se abre desde «Probar escritorio», directamente o al iniciar `legion-panel.exe --escritorio` desde una sesión interactiva sin elevar permisos. No instala servicios ni cambia el registro. Las preferencias de aspecto y mando son temporales durante el ensayo. Los archivos que se modifiquen y los favoritos que se guarden sí cambian.

1. El supervisor registra [un atajo independiente](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey). Si está ocupado, el ensayo no empieza. Conserva el manejador del proceso hijo. [Espera los mensajes y la terminación del proceso](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-msgwaitformultipleobjectsex) y comprueba su respuesta cada tres segundos.
2. Con el atajo o tras unos 15 s sin respuesta, pide el cierre solo a la ventana de su hijo. Pasados dos segundos, [enumera las ventanas](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows) y [solicita minimizar](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync) las superficies visibles de Inicio, la barra y el panel. Antes de cada solicitud valida el proceso, el identificador de ventana y la clase. La petición asíncrona no prueba que una ventana congelada se minimice. No termina procesos a la fuerza. Salir del panel, pasar a un juego o fallar al arrancar también lleva a la comprobación del escritorio.
3. El [rescate](src/rescue.rs) comprueba [GetShellWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getshellwindow) y la ventana de la barra. Ambas deben [responder en un tiempo acotado](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw). Si faltan ambas y las exclusiones lo permiten, intenta abrir una vez el Explorer del directorio de Windows y espera hasta 10 s. Un bloqueo temporal por sesión evita dos intentos de arranque simultáneos. Si solo aparece una, pertenece a otro programa o no responde, el rescate avisa cuando la sesión lo permite. Que respondan no garantiza que Inicio y Archivos funcionen.
4. El panel valida la ruta y la sesión del supervisor y conserva un manejador al proceso. Si este termina, el panel sale del ensayo y comprueba el escritorio. También se puede solicitar la comprobación con `Escritorio.exe --recuperar`. Si ambos fallan, queda la vía manual de Ctrl + Alt + Supr → Administrador de tareas → Ejecutar nueva tarea → `explorer.exe`, sin elevar privilegios. Esta vía no revierte directivas de inicio de sesión.

### Comprobación reproducible

Desde la carpeta del paquete, en una sesión local desbloqueada sin elevar permisos y con Cometa cerrada, usa PowerShell. El resultado se lee del proceso cuando termina.

```powershell
(Start-Process .\Escritorio.exe -ArgumentList "--comprobar" -Wait -PassThru).ExitCode
```

| Código | Interpretación |
|---|---|
| 0 | Explorer ha superado la comprobación de escritorio y barra |
| 10 | Escritorio inactivo o sesión bloqueada, no interactiva, desconectada o imposible de verificar |
| 11 | Exclusión preventiva, por ejemplo por elevación o presencia de Cometa |
| 12 | El diagnóstico no encuentra ni escritorio ni barra |
| 13 | Escritorio parcial, identidad no verificada o ausencia de respuesta |
| 14 | El supervisor no pudo iniciar el ensayo |
| 15 | El supervisor no ha podido confirmar la salida del proceso hijo |
| 64 | Argumentos no reconocidos |

Los códigos 14 y 15 corresponden al ensayo. El modo `--recuperar` sí puede iniciar Explorer y mostrar un aviso. Si la sesión cambia o la exclusión se activa, el rescate se inhibe. No queda un servicio para reintentarlo después. Si se configura una interfaz alternativa, debe existir una vía de recuperación externa que funcione incluso si no se ejecuta ningún binario del paquete.

**Antes de sustituir el escritorio de la cuenta** hay que probar el recorrido completo en Windows Pro aislado, con una cuenta de ensayo y otra de rescate que siga usando Explorer. La [directiva por usuario CustomShell](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) existe en Pro. [Shell Launcher](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) ofrece opciones de recuperación en Enterprise, Education e IoT Enterprise. Ninguna directiva se aplica en el paquete.

- Primero, medir en un escritorio normal el área útil antes del ensayo, con la barra activa, al plegarla y al salir. Comprobar el resultado con una aplicación maximizada, con tacto y con el atajo físico. Una aceptación de AppBar por sí sola no prueba la reserva.
- No está previsto activar Hyper-V ni cambiar la cuenta habitual. Un escritorio Win32 temporal permite probar el intercambio de iconos, pero comparte la sesión y los permisos de la cuenta. Las pruebas que requieren otro inicio de sesión siguen pendientes.
- Antes de plantear un cambio de escritorio habría que demostrar la recuperación y la reversión de la directiva desde una cuenta de rescate, incluida la vuelta al escritorio tras reiniciar. Hasta entonces se conserva Explorer.

### Criterios de recuperación pendientes

La directiva por usuario sigue sin aplicarse. Los siguientes criterios describen lo que falta por demostrar. La prueba de bandeja no aplica la directiva ni realiza ninguno de los cambios de sesión.

| Caso | Qué hay que demostrar |
|---|---|
| Línea base | Con Explorer, el diagnóstico devuelve 0 y funcionan Inicio, la barra y el Explorador de archivos. La cuenta de rescate puede iniciar sesión por separado. |
| Inicio alternativo | La cuenta de ensayo abre Inicio de Legion Panel sin Explorer. El diagnóstico devuelve 12. Se puede abrir una aplicación, cambiar de ventana y volver al escritorio. La otra cuenta conserva Explorer. |
| Salida normal y salida de emergencia | Probar por separado el botón de salida y Ctrl + Mayús + F11. Deben volver Inicio y la barra de Windows, abrirse una carpeta y obtenerse el código 0 sin un segundo arranque de Explorer. |
| Fallo al arrancar o al responder | Ensayar por separado panel ausente, caída, bloqueo en Inicio y pérdida del supervisor. Verificar que se puede recuperar el control aunque el panel no procese mensajes. |
| Paquete inaccesible o exclusión preventiva | Verificar que la cuenta independiente sigue teniendo acceso y permite volver a dejar la directiva del usuario en su estado anterior sin depender de un ejecutable del paquete. |
| Reversión | Tras retirar la directiva, comprobar dos inicios normales de la cuenta de ensayo, uno tras reiniciar. Confirmar el funcionamiento de Inicio, barra y archivos en ambos. |

Un código 0 solo cubre la respuesta de las ventanas comprobadas. Ningún caso se da por superado hasta verificar también su comportamiento interactivo.

### Qué aporta el análisis de Smooth

- El [diseño de Smooth](https://github.com/fursonek/smooth/blob/main/docs/DESIGN.md) y su [integración con la barra](https://github.com/fursonek/smooth/blob/main/crates/platform/src/taskbar.rs) distinguen la sustitución visual de la barra y el proceso Explorer. Smooth guarda el estado antes de ocultarla, reserva espacio y usa un proceso de recuperación. Su [modo de prueba](https://github.com/fursonek/smooth) deja la barra de Windows visible. Legion Panel mantiene la barra de Windows disponible también durante el ensayo.
- La [implementación de miniaturas](https://github.com/fursonek/smooth/blob/main/crates/compose/src/thumbs.rs) incluye una vía privada de DWM. Aquí se conserva la [API documentada](https://learn.microsoft.com/en-us/windows/win32/dwm/thumbnail-ovw) y se muestra el icono si falla. Los [muelles de Smooth](https://github.com/fursonek/smooth/blob/main/crates/motion/src/lib.rs) y su [incidencia sobre tacto](https://github.com/fursonek/smooth/issues/241) orientaron la revisión de continuidad, foco y cancelación. La implementación, las pruebas y los recursos de Legion Panel son propios o están documentados en los avisos del paquete.
- La [barra](src/platform/dock.rs) es una ventana con transparencia por píxel mediante [UpdateLayeredWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow) y WS_EX_NOACTIVATE. Se coloca en el área de trabajo del monitor activo. Los huecos transparentes dejan pasar el puntero. En modo reservado negocia una [AppBar](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars). Mantiene su sitio mientras se abre el panel y lo libera al salir o al bloquearse la sesión. Si el área de trabajo no refleja la reserva tras dos segundos, vuelve a flotar. [ManagedShell de Cairo](https://github.com/cairoshell/ManagedShell/wiki/AppBar) también distingue la convivencia con Explorer de gestionar el área de trabajo como shell principal. Mientras está habilitada y el panel oculto comprueba la visibilidad cada 500 ms y las exclusiones cada dos segundos. Se apoya en [el estado de presentación](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ne-shellapi-query_user_notification_state), el marco de la ventana y el teclado. No lee XInput en segundo plano.
- [Archivos](src/files.rs) usa [carpetas conocidas](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath) y [selección de elementos](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems). Lee nombres y metadatos de la carpeta elegida en un trabajo cancelable. Examina hasta 2.048 entradas por carpeta, con 24 niveles, sin recorrer subcarpetas automáticamente. Se omiten unidades de red, puntos de reanálisis y elementos ocultos o del sistema. Algunas carpetas redirigidas o de OneDrive pueden quedar fuera. El historial de navegación desaparece al cerrar el panel.
- La vista de unidades solo enumera letras locales de C a Z a petición del usuario. Comprueba la [asignación del dispositivo](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-querydosdevicew), el tipo, la [ruta de volumen](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumenameforvolumemountpointw) y el número de serie. No lee etiquetas. Descarta lecturas obsoletas si cambia la tarjeta. Un lector sin tarjeta o una unidad sin identidad comprobable pueden quedar fuera.
- Las [operaciones locales](src/file_ops.rs) abren los directorios sin seguir puntos de reanálisis, comprueban los metadatos de la selección y vuelven a comprobar los permisos antes de escribir. [CopyFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-copyfileexw) permite cancelar y falla si el destino ya existe. [SetFileInformationByHandle](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle) mueve y renombra sin reemplazar. Una copia puede durar hasta dos minutos. Al perder el foco se solicita la cancelación. Conviene verificar el destino tras una interrupción.

## Primera toma de contacto

El ZIP contiene tres programas nativos. El panel y la práctica comparten la lectura de XInput, el dibujo, la distribución de los controles y un bloqueo de instancia que impide usarlos a la vez. Ninguno necesita instalación.

1. **Practicar.exe** permite observar los dos sticks, los gatillos y los botones. En Tacto se marcan las seis tarjetas y los cuatro botones laterales, con el dedo o con el ratón. Y abre la ayuda y mantener B durante 1,2 segundos cierra la práctica. También se cierra al perder el foco. Su bucle de eventos solo trabaja con el estado de prueba en memoria y los controles de su ventana. Las asignaciones externas de Steam, Windows y Legion Space siguen activas.
2. **legion-panel.exe** gestiona ventanas, accesos, reproducción, brillo y volumen. LB y RB cambian de sección y LT y RT de página. En la biblioteca X abre Personalizar. Desde ahí se puede editar la lista de favoritos. A o un toque modifica la lista provisional. Si está llena puedes elegir qué entrada sustituir. X guarda y B descarta. El panel conserva los favoritos anteriores si falla la escritura.
3. **Escritorio.exe** supervisa el ensayo y el regreso al escritorio. Cierra la práctica y el panel normal antes de iniciarlo directamente.

## Apertura del panel

Con Cometa cerrada, comprueba el SHA-256 del ZIP, extrae el paquete completo en una carpeta nueva y verifica su contenido antes de abrir `legion-panel.exe`. Toca el reloj para consultar cómo encender y conectar los mandos. El atajo de la aplicación en ejecución es **Ctrl + Mayús + F10**. Asignar esa combinación a Y1 exige configurar un perfil aparte en Legion Space. También se puede volver a abrir el ejecutable. «Salir del panel» cierra la instancia y libera el atajo.

En Windows se mantiene Explorer. La aplicación no instala servicios, no sustituye el escritorio y no se inicia sola. Consume eventos de XInput en primer plano y conserva en memoria, solo mientras está abierta, los títulos de las ventanas y la copia de la pantalla que usa como fondo. Guarda en disco las preferencias, la organización de la biblioteca y los favoritos. La búsqueda funciona sobre los accesos conocidos y las aplicaciones del menú Inicio, que se lee de nuevo cada vez que se abre el panel. La lupa y el botón Y piden a Windows el teclado táctil. La tarjeta sube para que no la tape y enseña los tres mejores resultados. Mientras el teclado está fuera el mando es suyo y el panel solo atiende a B, que lo cierra. Al ocultarse, y fuera de la búsqueda, el panel lo quita, porque taparía las islas. Se dejan fuera las herramientas internas de Windows, los documentos, los enlaces, los desinstaladores y Cometa.

## Construcción

El paquete de prueba se genera desde macOS en Apple Silicon con Rust estable, el destino `x86_64-pc-windows-gnullvm` y LLVM-MinGW. El script de preparación añade el destino al toolchain activo y descarga el compilador en `target/tools`. Verifica su SHA-256 antes de extraerlo. La ejecución normal compila sin actualizar paquetes de Cargo.

```sh
./scripts/windows.sh --prepare
./scripts/windows.sh
```

En `dist` se generan dos ZIP con sus sumas SHA-256. El paquete del panel contiene los tres ejecutables, la guía, dos scripts opcionales, avisos de terceros y un manifiesto de integridad. El paquete de bandeja incluye `Bandeja.exe`, la guía de prueba, las licencias y el manifiesto. El antiguo diagnóstico para la máquina virtual se conserva como código y queda fuera de ambos ZIP. Los ejecutables piden un procesador con AVX2 (`x86-64-v3`), como el de la consola. No están firmados. No se debe instalar un certificado ni desactivar las protecciones de Windows para probarlos.

Para desarrollar en Windows x64, desde el entorno de compilación de Visual Studio con Windows SDK y `rc.exe` en la ruta, se prevé la siguiente secuencia. La ruta MSVC queda pendiente de prueba.

```powershell
cargo test --locked --all-targets
cargo build --locked --release
```

La lógica portátil y todo el dibujo admiten `cargo test --locked --all-targets` en el Mac. Las pruebas compiladas para Windows necesitan ejecución nativa. Los ejecutables de escritorio y el laboratorio requieren Windows. [La vista previa](examples/preview.rs) genera en el Mac las mismas imágenes que verá la consola, a partir de una carpeta con escritorios, iconos y portadas de prueba. También monta un vídeo con `ffmpeg`. Para generar la demostración sin datos personales ni material externo, usa `cargo run --release --example preview -- --demo target/demo`. Lo que cuesta cada movimiento a 2560 × 1600 se mide con `cargo test --release --lib -- --ignored --nocapture time_to_draw`.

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

## Verificación de la 0.12.0

- Pasaron las 279 ejecuciones en macOS con `cargo test --locked --offline --all-targets -- --include-ignored`, incluidas las dos que se omiten en la ejecución rápida. Se desglosan en 225 de biblioteca, 22 de Bandeja, 7 del supervisor, 6 de laboratorio, 4 del panel y 15 de integración.
- La revisión de [pantallas](src/ui.rs) cubre 17 tamaños, con y sin mando. Se incluyeron las últimas filas incompletas, cierre del teclado, movimiento reducido, accesos con un mismo identificador, guardado fallido, biblioteca vacía y restauración. Se comprobó que la bandeja descarta nombres ambiguos, multilínea y recortados al asignar iconos.
- Pasaron el formato y Clippy estricto en Mac y para Windows x64. Se compilaron ocho binarios de prueba de Windows sin ejecutarlos. Se validaron los dos ZIP, sus sumas SHA-256 y los 14 archivos de sus manifiestos.
- La [demo](examples/preview.rs) se genera con `cargo run --release --example preview --locked --offline -- --demo target/demo`. Acepta como último argumento un directorio con los 14 iconos de muestra en BGRA de 256 × 256 definidos en el ejemplo. Sin ese argumento se usan seis símbolos de prueba. Ambas variantes utilizan datos simulados y guardan cambios solo en memoria. Las imágenes de muestra no se incluyen en el paquete de Windows.
- El vídeo con iconos tiene 3.618 fotogramas a 1920 × 1200 y 60 fps (60,30 s). El receptor de Bandeja tiene una demo separada de 480 fotogramas a 552 × 612 y 60 fps (8 s). Los dos se decodificaron completos.
- **Pendiente en la Legion**. Verificar los iconos que entrega Windows, la persistencia tras reiniciar el panel, el giro, el tacto y el mando. Ensayar después el receptor independiente y la recuperación antes de plantear la sustitución de Explorer en la cuenta.

## Verificación de la 0.11.0

- En macOS pasaron 267 ejecuciones con `cargo test --locked --offline --all-targets -- --include-ignored`. Se desglosan en 213 de biblioteca, 22 de Bandeja, 7 del supervisor, 6 de laboratorio, 4 del panel y 15 de integración. El dibujo se comprueba en 17 tamaños. Se probaron el orden con filtro, el cambio de foco, los niveles, el alto contraste y la retirada de iconos.
- Formato y Clippy estricto correctos en la compilación local y Clippy para Windows x64. Se generaron ocho binarios de prueba para Windows sin ejecutarlos. Se validaron los dos ZIP y los 14 archivos enumerados por sus manifiestos SHA-256.
- Las demos usan datos ficticios. La del panel dura 47,05 s a 1920 × 1200 y recorre los temas, la bandeja y la ordenación de documentos. La de Bandeja dura 8 s a 552 × 612 y recorre siete operaciones simuladas. Se decodificaron los 2.823 y 480 fotogramas, respectivamente. Ambos vídeos se exportaron a 60 fps.
- En una medición local en modo release a 2560 × 1600, el primer dibujo de Inicio llevó 54,62 ms. El cambio de foco con el fondo en memoria dio una mediana de 0,86 ms y un percentil 95 de 1,03 ms en 100 muestras. La prueba mide dibujo en memoria en el Mac. Quedan fuera Windows, la presentación en pantalla y los mandos.
- **Pendiente en la Legion**. Validar primero la interfaz y la salida del ensayo con Explorer activo. Comprobar después el receptor independiente en el escritorio temporal y la recuperación del escritorio antes de plantear un cambio de inicio de sesión. El paquete no aplica ese cambio.

## Verificación de la 0.10.0

- En macOS pasaron 250 ejecuciones con `--include-ignored`, incluidas 198 de biblioteca, 20 de Bandeja, 7 del supervisor y 15 de integración. Las pruebas nuevas cubren 17 tamaños de pantalla, actualizaciones tardías de los iconos, cambios de orden, foco, vuelta al fotograma inicial, cancelación de ediciones y pérdida del escritorio activo durante el diagnóstico.
- La [demo](examples/preview.rs) se genera con `cargo run --release --example preview --locked --offline -- --demo target/demo`. Usa un catálogo ficticio, recorre Inicio y el editor, cambia el orden de los accesos en memoria y muestra la nueva barra. También guarda ejemplos de las cuatro horas del día, orientación vertical y alto contraste. No mide la fluidez de Windows.
- Queda pendiente ejecutar en Windows las pruebas nativas del escritorio, del controlador y de la bandeja. La prueba de botones con ventana oculta comprueba también que el aviso «en uso» no sustituye los controles y que una selección caducada deja de ser válida.

## Verificación de la 0.9.0

- En macOS pasaron 238 ejecuciones con `--include-ignored`, incluidas 20 del nuevo programa de bandeja. Cubren las 1.484 posibles longitudes truncadas del mensaje, propietarios caducados, cambios de GUID, imágenes con transparencia y máscara, un máximo de 64 registros, retirada y selección sin repeticiones. Se probaron también once invocaciones de la consola y el rechazo de la sobrescritura de una vista.
- El vídeo de ocho segundos a 60 fps se obtiene en macOS con `cargo run --offline --locked --bin bandeja -- simular --fotogramas`. La salida es BGRA sin comprimir de 552 × 612, destinada a una tubería de vídeo. El visor y el vídeo usan el mismo dibujo. Los datos y las imágenes de la simulación son ficticios.
- Clippy estricto pasó en macOS y para Windows x64. Las pruebas nativas se compilaron sin ejecutarse. En Windows falta validar el escritorio temporal, las llamadas de Shell32 entre procesos y el dibujo de los iconos que Windows entregue. El analizador portátil admite muestras de WOW64, pero todavía no se ha probado con una aplicación de 32 bits.

## Verificación de la 0.8.0

- En macOS pasaron 218 ejecuciones con `--include-ignored`, incluidas 6 del laboratorio y 15 de integración. Las pruebas cubren cambios de identidad de botones, acciones canceladas, estados de hardware ausentes, navegación, ajuste del volumen y zonas de toque al girar la pantalla. Se comprobó que los botones nuevos esperan a que la etiqueta sea legible durante la animación, incluso al actualizar dos veces seguidas, y aparecen al instante con movimiento reducido.
- Clippy estricto pasó en macOS y para Windows x64. Las pruebas nativas de Windows se compilaron sin ejecutarse. Quedan pendientes su ejecución, la comprobación de la bandeja en la compilación real de Windows y la recuperación en el invitado de Hyper-V.

## Verificación de la 0.7.0

- En macOS pasaron 201 ejecuciones con `--include-ignored`, incluidas 5 del laboratorio. El vídeo de demostración se generó con datos ficticios a 1920 × 1200 y 60 fps. Es un dibujo del programa y no mide la latencia en la consola.
- La ejecución nativa en Windows, la interacción en la Legion y la recuperación en Hyper-V siguen pendientes. Los resultados anteriores corresponden exclusivamente a la versión que se indica en el apartado siguiente.

## Verificación de la 0.6.1

- En macOS pasaron 178 ejecuciones con `--include-ignored`. Se verificaron formato, Clippy estricto en macOS y para Windows y compilación cruzada sin actualizar dependencias.
- En la Legion, por SSH con la consola bloqueada, pasaron 223 ejecuciones con `--include-ignored --test-threads=1`. Fueron 160 de biblioteca, 12 del supervisor, 18 del panel, 18 de práctica y 15 de integración. El panel y la práctica comparten las 18 pruebas de plataforma. Se verificaron el ZIP y los nueve archivos del manifiesto mediante SHA-256. Los tres ejecutables de distribución terminaron sin dejar procesos al iniciarse en la sesión 0. Los comandos de diagnóstico y rescate devolvieron 10 en esa sesión y una opción desconocida devolvió 64. La consulta de estado de la consola física confirmó el bloqueo.
- Se usaron archivos temporales para las operaciones, los conflictos y la cancelación. Se detectó el volumen del sistema sin listar sus archivos. La sustitución de tarjetas se simuló. Los botones, la barra y el escritorio se probaron en ventanas ocultas.
- El supervisor gestionó procesos de prueba que terminaban con y sin error, un arranque fallido con un proceso auxiliar de rescate, una ventana sin respuesta y un mensaje de atajo simulado. Se comprobaron dos procesos auxiliares con ocho ventanas ocultas para excluir instancias y clases ajenas. Se validó que dos intentos simultáneos solo permiten un iniciador. Se rechazó una ventana con sesión o propietario incorrecto y un identificador de ventana ya destruida. El panel identificó el final de un proceso auxiliar mediante su manejador. La prueba de cuelgue usa plazos abreviados. No se cerró Explorer, no se simuló la pulsación física ni se inició sesión con otra interfaz.
- En la prueba de dibujo en la Legion, a 2560 × 1600, el primer escritorio tardó 28,91 ms. En 100 cambios de foco la mediana fue de 2,74 ms y el percentil 95 de 3,23 ms. Durante la animación se repinta solo el icono. En 1.000 muestras su mediana fue de 4,30 µs. A 1600 × 2560 las medianas fueron de 3,28 ms y 4,90 µs, respectivamente.
- En siete transiciones a 2560 × 1600 las medias sintéticas de dibujo fueron de 0,2 a 1,6 ms por fotograma. La [medición](src/stage.rs) toma el mejor tiempo de cada fotograma en cinco pasadas. Estas mediciones no incluyen la presentación en pantalla, la composición de DWM ni la latencia táctil. No acreditan 144 Hz reales.

## Pruebas interactivas pendientes

| Recorrido | Resultado que se debe comprobar |
|---|---|
| Biblioteca | Probar apertura desde Inicio, última página incompleta, cambio de vista y orden, ocultar todo y restaurar, guardar y descartar. Volver a abrir y comprobar que el foco, los favoritos y la búsqueda siguen siendo coherentes. |
| Iconos de aplicaciones y documentos | Contrastar varias aplicaciones de la Tienda y de escritorio con Inicio. Comprobar el icono del ejecutable si falla Inicio, los de PDF y carpetas, los tipos desconocidos y el caso de nombres de bandeja ambiguos. |
| Inicio personalizado | Cambiar el cuarto favorito al primer puesto, descartar, repetir y guardar. Comprobar orden, foco, nombres en Narrador, giro, punto de ventana en uso, iconos tardíos y juego con confirmación. Probar X, Y, Fin y la salida independiente. |
| Bandeja del panel | Comprobar volumen, silencio, cambio de salida de audio, carga, batería y red con y sin base. Girar entre lecturas. Comprobar la vuelta desde cada tarjeta con mando, tacto y teclado. |
| Iconos de Windows | En el escritorio habitual, comparar los botones visibles y el desplegable con la lista. Probar una acción inocua y después cerrar su aplicación antes de confirmar. Comprobar el rechazo de la selección antigua. |
| Icono de Legion Panel | Probar el clic, Win + B, teclado y menú contextual. Confirmar que desaparece al salir. Solo en el invitado, comprobar que reaparece una única vez tras reiniciar Explorer. |
| Barra con varias aplicaciones | Abrir dos ventanas de una aplicación y una cuarta ventana de otra. Verificar selección, giro, cierre durante un toque, plegado y reanudación tras bloquear. |
| Copia de carpetas en Windows | Probar árboles vacíos y anidados, una tarjeta de prueba, conflicto, falta de espacio e interrupción. Verificar que se conserva el original, sin sobrescribir ni publicar una carpeta parcial. |
| Diagnóstico antes y después del ensayo | Confirmar código 0 en ambas comprobaciones y verificar Inicio, Explorador y barra manualmente. Registrar también el comportamiento al bloquear y reconectar |
| Ensayo desde Ajustes y desde Escritorio.exe | Inicio aparece sin abrir el panel encima. Comprobar foco, F9, F10 y F11 con Ctrl + Mayús, devolución a la ventana anterior y comportamiento al bloquear y reanudar |
| Unidades y tarjetas SD | Extraer una tarjeta de prueba sin actividad y volver a insertar otra. Verificar actualización, invalidación de selecciones y copia al destino conocido |
| Práctica con la consola en ambas orientaciones | Alcanzar las diez zonas con los pulgares, comprobar ambos sticks, los dos gatillos y salir con B |
| Abrir y cerrar sobre el escritorio, una ventana maximizada y un vídeo | El fondo no parpadea ni salta. Las islas crecen sin tirones a 144 Hz |
| Mandos acoplados, separados, uno retirado y reconexión con A pulsado | Sin pulsaciones heredadas, ayuda accesible y salida táctil en todos los casos |
| Alternar T3 y dos ventanas de Edge, cerrar un destino y minimizar otro | Se conserva el borrador y no hay acciones sobre otra ventana. Las miniaturas aparecen en su hueco |
| Búsqueda con la lupa, con Y y con Legion L + B, con espacios, Tab y Narrador | El teclado táctil sale y los resultados quedan a la vista. Con el mando se escribe sin mover el panel, LB y RB cambian de resultado, Menú lo abre y B cierra el teclado. Al ocultar el panel el teclado se va con él, y si ya estaba fuera al abrirlo, se quita. Revisar lectura, foco y legibilidad |
| Abrir T3, una aplicación de la Tienda, una de escritorio y un juego de Steam desde «Biblioteca» | La lista coincide con Inicio. T3 conserva sus opciones táctiles. El juego pide confirmación y cierra el panel |
| Música en Spotify y en Edge, con y sin portada | Título, portada, tiempo y órdenes corresponden al reproductor que suena |
| Volumen con auriculares, brillo interno, ahorro de energía y dock | Se refleja el nivel efectivo o se ofrece el ajuste de Windows |
| Bloquear, suspender y reanudar diez veces | No reaparecen órdenes antiguas. Se puede volver a abrir |
| Probar 60 y 144 Hz, 150–225 %, 1280 × 800 y 2560 × 1600 | Medir 100 aperturas en caliente por frecuencia y 20 toques por control. Objetivos de p95 ≤150 ms y 19 aciertos de 20 |
| Activar la barra y plegarla, cambiar de favorito y volver | Mantiene el foco de la app hasta confirmar. Verificar los huecos, el giro, el teclado, la pantalla completa y el bloqueo |
| Explorar una carpeta con varias páginas, filtrar, volver y abrir en Explorer | Una sola acción al soltar. El archivo queda seleccionado. B conserva la selección del padre |
| Deslizar sobre una aplicación y volver al punto inicial | El arrastre cancelado nunca abre la aplicación |
| Comprobar el proceso oculto y salir del todo | Sin sondeo de mando en segundo plano. Verificar memoria, CPU, ausencia de bloqueo de suspensión y liberación del atajo |

**Dron.** No ejecutar junto con Cometa, ni siquiera en modo demo. El bloqueo preventivo cubre los nombres de proceso conocidos y el mutex de sesión. Con la barra apagada el programa oculto no vigila procesos. El sondeo de la barra opcional tampoco garantiza aislamiento. Sal del panel y restaura el perfil de fábrica o de vuelo antes de iniciar Cometa. Ensaya exclusiones solo con simulaciones, sin conectar aeronaves.
