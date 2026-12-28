# Desarrollo y pruebas de Legion Panel

[Volver al proyecto](README.md) · [Guía de uso](LEEME.txt) · [Bandeja experimental](BANDEJA.md) · [Rescate](RESCATE.md)

La interfaz está escrita en Rust. El mismo código calcula el diseño, dibuja cada pantalla y determina sus zonas táctiles en la aplicación, la demo y las pruebas. Windows se encarga de las ventanas, el audio, las miniaturas en vivo y los controles nativos.

## Punto de reanudación

**Proyecto en pausa desde el 28 de diciembre de 2026.** El código fuente de la última compilación probada en la consola coincide con [`a749d98`](https://github.com/josete734/legion-panel/commit/a749d980e7780399f3851ad26d3f4befafeecb84). La versión 0.19.0 se probó localmente. La [última publicación](https://github.com/josete734/legion-panel/releases/tag/v0.14.1) sigue en la 0.14.1.

La consola de pruebas volvió a Explorer. Se retiraron la selección del escritorio para la cuenta, la tarea de comprobación, el acceso de Inicio, las instalaciones, las copias portátiles, Rescate y los datos de prueba. Se eliminó el vínculo local con Neo y se retiró su dispositivo de OpenClaw. Las notas de instalación de las secciones siguientes describen pruebas anteriores.

En la revisión de cierre pasaron 553 pruebas de Rust, 14 de Node y 5 de Python en macOS. El formato y Clippy pasaron para el código de la rama principal, incluida la comprobación cruzada para Windows x64. No se repitieron las pruebas de la consola tras desinstalar.

### Incidencia pendiente con Legion Space

| Hora local | Observación en la sesión de la 0.19.0 |
|---|---|
| 16:57:54 | El supervisor inició el panel. El usuario confirmó que veía Inicio y «Hablar con Neo». |
| 16:58:09 | La comprobación de inicio terminó con código 0 sin Explorer. |
| 17:00:37 | Se inició Legion Space. El aviso inicial de conexión desapareció y se observó tráfico HTTPS. Windows indicaba acceso a Internet. |
| 17:01:21 | El supervisor inició Explorer. Legion Space seguía en ejecución. No se encontró un error de aplicación de Windows que explicase la recuperación. |

El [supervisor](src/recovery.rs) muestra la causa en un aviso transitorio. Se desconoce qué comprobación falló. El orden de los hechos no permite atribuir la salida a Legion Space ni a la red.

En una sesión de servicio aislada se observó que la barra declaraba once botones mientras Windows la marcaba como oculta. La prueba falló en el fotograma inicial, antes de simular la apertura de Space. La rama [`wip/legion-space-visibility`](https://github.com/josete734/legion-panel/tree/wip/legion-space-visibility) conserva la prueba y un cambio experimental de `ShowWindow` a `SetWindowPos`. El cambio compiló pero quedó sin ejecutar. No se incluyó en `main`.

### Orden de trabajo al retomar

1. [Compilar y probar](#compilación) en un entorno limpio. Mantener Explorer y la vía independiente de recuperación. Conservar los tiempos de supervisión y la exclusión de Cometa.
2. Distinguir los fallos de proceso, Inicio, barra y bandeja. Conservar localmente un diagnóstico acotado con versión, hora y motivo, sin títulos, rutas, audio ni texto de conversaciones.
3. Comparar la prueba `supervisor_can_validate_the_real_strip_when_space_opens_and_closes` de la rama experimental con y sin el cambio de visibilidad, solo en una sesión de servicio aislada. Separar ese resultado del ensayo en una sesión interactiva.
4. En una cuenta de laboratorio, comprobar apertura y cierre de Space, gesto desde el borde inferior, **Inicio**, Ctrl + Mayús + F9 y recuperación con Ctrl + Mayús + F11. Confirmar con el mando la vuelta con **B** desde Neo y revisar los cambios de menú en la pantalla real.
5. Si se retoman las pruebas de voz, vincular un dispositivo nuevo con los permisos mínimos. La autenticación y una consulta funcionaron. La verificación estricta de dos turnos fue irregular y la sesión de audio en directo falló en el proveedor antes de abrir el micrófono. Validar por separado el contexto, el audio y la cancelación.

## Cambios de 0.19.0

### Escritorio de la cuenta en Windows 11 Pro

La [directiva de interfaz personalizada de usuario](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) permite que Windows inicie el supervisor Win32 al entrar. La selección se mantiene separada del instalador. Se conservan el binario de Explorer, el valor de equipo, la salida de emergencia y Rescate. [Shell Launcher](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) está destinado a Enterprise, Education e IoT Enterprise. Cambiar la interfaz de inicio no hace que el panel implemente todas las funciones del shell de Windows. Siguen vigentes los límites de bandeja, accesos de terceros, teclas del sistema y compatibilidad de aplicaciones de las secciones siguientes.

Antes de actualizar un escritorio ya seleccionado, guarda el script y los manifiestos correspondientes a la versión instalada. En la sesión con Explorer, retira **solo** la selección de esa versión con su propio `DisableInstalled`. La revisión 401fa58 corresponde a la 0.18.0. El instalador comprueba que la política haya quedado libre. Comprueba el acceso de Inicio, el recibo, los archivos de ambas versiones y la posibilidad de volver antes de seleccionar la versión nueva con su propio Rescate. Si falla la comprobación, conserva Explorer. Nunca encadenes un cierre de sesión automático.

### Interacción y red

- El cambio entre páginas sustituye el contenido completo del menú en la primera imagen. Los controles se colocan antes de presentar la región unificada. Al abrir desde Inicio se funden los píxeles que el panel ya había dibujado con su fondo. Se liberan al terminar la transición. Se conservan el bloqueo de pulsaciones atrasadas, los gestos en listas y el movimiento reducido.
- La barra plegada o cubierta deja una zona táctil central en el borde inferior. Una ventana [sin activación](https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles) recibe [mensajes de puntero](https://learn.microsoft.com/en-us/windows/win32/inputmsg/wm-pointerdown). Un contacto primario ascendente puede mostrar la barra durante 6,5 segundos. No hay un gancho global. La política de presentación, el bloqueo, el teclado y el modo exclusivo pueden impedir el gesto. En Legion Space queda un botón plegado. Inicio puede minimizar su ventana activa y la barra recupera su estado al salir.
- La bandeja separa el tipo de adaptador físico del [estado agregado de Windows](https://learn.microsoft.com/en-us/windows/win32/api/netlistmgr/nf-netlistmgr-inetworklistmanager-getconnectivity). No consulta direcciones externas. El [indicador NCSI](https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/troubleshoot-ncsi-guidance) puede variar con la ruta, la suspensión y el resultado de las sondas. Un estado positivo no prueba que cada servicio de Lenovo responda.

### Voz de Neo

- La conversación por turnos usa un reconocedor privado SAPI y la salida de voz de Windows. Admite 500 caracteres por turno y hasta dos reintentos seguidos. La vista previa muestra hasta 120 caracteres. La revisión manual mantiene su límite de 120. La consulta se envía al agente principal de OpenClaw con un identificador nuevo por conversación. Durante la respuesta no se mantiene abierto el micrófono. La lectura no interpreta XML. El atajo R3 conserva la revisión manual.
- La [sesión Talk en tiempo real](https://docs.openclaw.ai/nodes/talk/realtime-sessions) requiere el transporte del gateway, el proveedor Google, audio mono PCM16 a 24 kHz en ambas direcciones y el rol ya emparejado con los permisos de lectura y conversación. El cliente rechaza otros destinos y solo admite consultas al agente. Los paquetes de entrada duran 20 ms. La salida tiene espacio para 3000 paquetes pendientes y ocho en reproducción. Se recomiendan auriculares porque no hay cancelación de eco propia. El micrófono se abre después del evento de disponibilidad. La sesión termina al salir, perder el foco o alcanzar diez minutos. La desconexión de la red no garantiza cancelar una consulta ya aceptada en el mini.
- Las pruebas de enlace optativas usan las tuberías de la cuenta vinculada. `--neo-turn-check` con `two-test-questions` envía dos consultas de prueba. `--neo-live-check` con `one-silent-frame` exige confirmación del proveedor, envío de silencio generado y cierre. Ninguna de ellas abre el micrófono ni los altavoces. Las pruebas ordinarias de Node simulan el transporte sin salir a la red.

### Verificación de la 0.19.0 el 28 de diciembre

- En el Mac mini pasaron 553 pruebas de Rust, incluidas las opcionales, 14 de Node y 5 de Python. Formato y Clippy sin avisos en macOS y para Windows x64. La galería de desarrollo produjo 105 vistas con datos de ejemplo. La prueba de cambio de menú alterna siete páginas a intervalos de 16 ms. Comprueba en cada salto la opacidad, la única hoja visible y las zonas de pulsación. Otra prueba compara el primer fotograma de Inicio con los píxeles de origen y comprueba su liberación. Falta medir los cambios en el dispositivo.
- Se probó el cliente de la candidata en la Legion con el emparejamiento existente. Dos consultas al agente principal de OpenClaw en el mini compartieron contexto. La prueba silenciosa de Talk falló en el proveedor antes de abrir dispositivos. La simulación local de Node recibió 1000 paquetes de 20 ms y sus marcas, y reanudó el envío tras la congestión. No acredita rendimiento, eco ni latencia de una conversación física.
- La sesión con la 0.18.0 tenía Internet según Windows a las 15:52. Legion Space 1.4.4.41 arrancó a las 15:55. Explorer volvió a las 15:56. Entre las 15:58 y las 16:02, NCSI registró fallos de sondeo. Se observó otra desconexión de la red privada tras suspensión. No se pudo atribuir el aviso de Space a la sustitución de Explorer. Para aislarlo hay que comparar el mismo arranque de Space con ambas interfaces y registrar el estado de Windows en el momento del aviso.
- En la primera comprobación de la candidata con la barra ajustada pasaron 165 ejecuciones de los binarios y 555 de 558 casos de la biblioteca. Cometa se abrió durante esta última tanda. Los tres fallos fueron de limpieza de ZIP interrumpidos, que requiere que la exclusión de vuelo esté libre. No se completó el bloque de integración. La ejecución posterior de la compilación final se detalla abajo.

### Instalación de la 0.19.0 en la Legion

- Compilación local con el mismo código que la revisión `a749d98`. Dos empaquetados con las mismas sumas de los cuatro archivos de distribución. El instalador contenía exactamente una copia del paquete verificado. Las 105 vistas previas coincidieron antes y después de mejorar el primer fotograma de Inicio.
- Con Cometa cerrada pasaron 745 de 745 ejecuciones de Rust por binario en Windows 11 Pro x64 26300. Se incluyeron las 27 opcionales y 19 de integración. El recuento incluye código compartido entre Panel y Practicar. Se cotejaron los nombres con la lista de cada binario. Pasaron los tres casos de ZIP anteriores, la cola de 3000 paquetes en memoria, los eventos de puntero en ventana oculta, la voz de Windows en memoria y la instalación y vuelta con los recursos de las dos versiones en un directorio aislado.
- El instalador respondió 0 a `--comprobar`. Con corriente y Explorer activo se retiró la selección de la 0.18.0 con su script original. El auxiliar temporal, con el contenido verificado del instalador y la API de instalación, devolvió 0 en las tres operaciones de comprobación previa, instalación y comprobación posterior. Se ejecutó con permisos normales y se retiró con sus tareas y archivos de prueba. Se verificaron los once archivos y el recibo de cada instalación, 0.19.0, 0.18.0, 0.17.1 y 0.17.0, además de la portátil y los cinco archivos de Rescate. Inicio apunta a la 0.19.0 sin argumentos.
- Se seleccionó `Escritorio.exe` de la nueva instalación en la directiva del usuario. La configuración de equipo sigue en Explorer. La tarea limitada con retraso de 20 segundos completó la prueba previa con resultado 0. No hay temporizador de ensayo ni tarea de la 0.18.0. Laboratorio devolvió 0 en `verificar` y 1 en `equipo`, que informó de la selección del paquete. En ese comando el 0 corresponde a la configuración predeterminada de Explorer.
- Con la portátil final en la Legion, la autenticación y la consulta de una frase se verificaron. El ensayo de dos turnos obtuvo una respuesta inesperada en la primera pregunta y se detuvo. La prueba silenciosa de Talk volvió a fallar en el proveedor. No se abrió el micrófono real.

## Estado de 0.18.0

La 0.18.0 está instalada en la Legion con Windows 11 Pro x64. El menú Inicio apunta a la nueva versión. El escritorio de la cuenta se ha configurado por separado. Se conservan las versiones 0.17.1 y 0.17.0.

- **Bandeja propia.** Con el supervisor activo y sin Explorer, los iconos compatibles admiten activación y menú, aunque no haya ventanas abiertas. Se valida de nuevo la identidad y la generación del registro antes de publicar el [evento de selección o de contexto](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw). Los avisos clásicos se reducen a un indicador temporal. Los límites de mensajes privados y de confianza del emisor se detallan en [Bandeja](BANDEJA.md).
- **Energía.** El escritorio alternativo supervisado exige dos pasos con «Volver» seleccionado y bloquea la confirmación durante una copia. Usa el [comando de Windows](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/shutdown) del directorio del sistema con `/s` o `/r`, `/t 0` y sin `/f`. Se probaron las opciones y los argumentos. Las pruebas no apagan ni reinician el equipo.
- **Archivos.** Se reconocen asignaciones SMB compatibles del redirector de Windows. La unidad de red se mantiene en modo lectura y se vuelve a comprobar al operar. Las pruebas usan nombres de dispositivo y carpetas locales de ensayo. No había una asignación SMB en la sesión de servicio.
- **Paquetes.** Se cotejaron los tres ZIP y el instalador, incluido el contenido exacto de las versiones 0.17.1 y 0.18.0 incrustado en sus respectivos instaladores. En la Legion se verificaron los once archivos del panel y los cinco de Rescate, en carpetas distintas. Se comprobaron los once archivos de cada instalación anterior y la presencia de ambos recibos. El instalador nuevo solo se ejecutó con `--comprobar` fuera de las pruebas aisladas.
- **Pruebas del 28 de diciembre de 2026.** En Windows 11 Pro 26300 pasaron 732 ejecuciones de Rust por binario, incluidas las 27 opcionales y 19 de integración. El cotejo por nombre y binario conservó las 726 anteriores. Las tres pruebas de bandeja pasaron otras diez rondas en un escritorio aislado. En macOS pasaron 546 pruebas de Rust, siete de Node y cinco de Python. Clippy sin avisos en ambos destinos.
- **Sesión.** Laboratorio verificó paquete y equipo desde SSH. Las seis medidas interactivas y las dos comprobaciones de rescate devolvieron 10 en la sesión de servicio. En la sesión del usuario, con permisos normales y Explorer activo, base, bandeja y ambas comprobaciones devolvieron 0. La medida panel devolvió 1, como correspondía mientras Explorer seguía presente.

### Escritorio de la cuenta instalada

El 28 de diciembre de 2026 se autorizó el cambio definitivo. Se usó un ejecutable temporal con el mismo contenido verificado del instalador y su API `Setup`, limitado a la transición 0.17.1 → 0.18.0. Se ejecutó sin elevación y se retiró al terminar. Las comprobaciones anterior y posterior y la instalación devolvieron 0. Se cotejaron los tres manifiestos con los ZIP originales, los once archivos de cada versión, el destino sin argumentos del menú Inicio y los dos recibos de actualización. Se confirmó que el motor del instalador ofrecía volver a la 0.17.1 antes de activar la directiva.

La opción explícita `EnableInstalled` de [trial-shell.ps1](scripts/trial-shell.ps1) selecciona el supervisor de la instalación en la [directiva del usuario](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell). Usa los mismos dos resúmenes de manifiesto del ensayo y verifica el acceso de Inicio. La configuración de Winlogon del equipo sigue en Explorer. No se crea un segundo acceso de arranque, ni hay un temporizador de retirada. Se mantiene la sesión actual hasta que el usuario salga.

La única tarea de inicio añadida a la cuenta se ejecuta una vez por entrada a los 20 segundos, con permisos normales. Comprueba el escritorio y, con `-WithTailscale`, respeta el inicio existente del cliente firmado. Si faltan tanto el panel como el supervisor, consulta dos veces la copia de Rescate verificada, con tres segundos de separación. Solo solicita abrir el Explorer del sistema si ambas lecturas dan 12, la directiva sigue seleccionada y no han aparecido el panel, el supervisor ni Explorer. El resultado 16 registra un intento de rescate y requiere comprobar el resultado. La tarea no modifica la directiva.

**Comprobaciones con la sesión original abierta.** `InstalledStatus` distingue la selección instalada de la portátil y muestra el último resultado de la tarea. La comprobación de recuperación desde la tarea, la medida `vuelta` y ambas consultas de rescate dieron 0. `Laboratorio.exe equipo` indicó «Escritorio del paquete» y devolvió 1, esperado al apartarse de la configuración predeterminada de Windows.

**Primer reinicio con la instalación, 28 de diciembre de 2026.** Windows arrancó a las 15:51:42. El supervisor de la 0.18.0 inició el panel instalado en la misma sesión. Se verificaron la ruta, la versión y la relación entre ambos procesos. La tarea de inicio de las 15:52:16 terminó con código 0. El cliente de Tailscale arrancó a las 15:52:25 y se recuperó la conexión SSH desde el Mac. No había procesos de Explorer.

La primera consulta posterior de `Laboratorio.exe panel` devolvió 1 con dos muestras sin verificar. Las cuatro repeticiones siguientes devolvieron 0. Sus ocho muestras confirmaron que Explorer estaba ausente y que respondían el panel con su supervisor y la bandeja propia. Se mantuvieron los procesos originales y no se encontraron eventos de error o bloqueo de esas aplicaciones desde el arranque. Se desconoce la causa de la primera lectura. No se provocó una caída ni se interactuó con la pantalla.

**Vuelta a Windows.** Ctrl + Mayús + F11 permite salir del escritorio supervisado en la sesión actual. Para restaurar Explorer también en los siguientes inicios, usar `DisableInstalled` en la cuenta original con permisos de administrador. Retira solo la directiva coincidente y la tarea del escritorio instalado. Comprobar `InstalledStatus` y el escritorio normal antes de cambiar de versión, desinstalar o quitar la carpeta. Si el panel y el supervisor faltan, se puede abrir `Rescate.exe` desde el Administrador de tareas siguiendo [Rescate](RESCATE.md).

### Ensayo temporal de inicio de sesión

[trial-shell.ps1](scripts/trial-shell.ps1) es una herramienta de desarrollo separada de la distribución. Solo está prevista para una sesión atendida y una [directiva de interfaz personalizada del usuario](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) inicialmente ausente. Usa un operador con permisos de administrador sobre la propia cuenta. Exige alimentación externa, Explorer activo, las carpetas portátiles de la 0.18.0, ausencia de conflictos y el árbol de directiva de sistema del usuario sin crear. Conserva los permisos y las políticas de ejecución de Windows.

1. Comprueba [Rescate](RESCATE.md), el acceso de recuperación externo y la medida base de [Laboratorio](LABORATORIO.md). Verifica los ZIP en el equipo de origen. Para `-PanelManifest` y `-RescueManifest` usa las sumas SHA-256 de los dos ficheros SHA256SUMS.txt de esos ZIP de confianza. No las obtengas de la copia que quieres comprobar.
2. El modo predeterminado `Status` solo consulta. Con `-Mode Rehearse` y los dos resúmenes se prueba el temporizador con un marcador de otro nombre. El ensayo conserva una cadena que no coincide y retira el marcador correcto al vencer el plazo de 25 segundos. Verifica que desaparezcan el marcador, la clave vacía y la tarea.
3. Solo con el usuario delante y su trabajo guardado, `-Mode Arm` con los mismos resúmenes programa primero la retirada y después selecciona el supervisor de la portátil. El usuario cierra sesión y entra de nuevo. El primer disparador que se ejecute intenta retirar la directiva, a los ocho minutos de prepararla o [cuatro minutos después de entrar](https://learn.microsoft.com/en-us/windows/win32/taskschd/logontrigger). Se requiere una sesión del usuario. La suspensión, el cierre de sesión o un fallo del Programador pueden retrasar la retirada. El temporizador no ejecuta programas del paquete ni toca un valor diferente.
4. Mide `panel` en la sesión local con permisos normales. Para volver manualmente usa Ctrl + Mayús + F11 y mide `vuelta` mientras siga vigente la directiva. Al terminar o para cancelar antes, ejecuta `-Mode Restore` con la cuenta original para retirar el valor coincidente si queda, la clave vacía y la tarea. Confirma `Status` y mide `reversion` al volver a entrar. Si hay una discrepancia se conserva el valor y se requiere revisión manual. No cierres el ensayo sin verificar la retirada.

**Comprobación sin conexión.** El modo `Measure` toma una muestra con el usuario sin elevar. Durante el ensayo real se programa una medida `panel` a los 20 segundos de entrar. La tarea local limitada devuelve su resultado aunque el Mac no esté conectado. `Status` lee el código y `Restore` lo recoge antes de eliminar ambas tareas. El código 267011 indica que la tarea aún no se ha ejecutado. El código 1 de Laboratorio indica que el estado solicitado no se ha confirmado. Una copia de otra carpeta no acredita el escritorio del paquete probado.

Con `-WithTailscale`, la comprobación busca el acceso común habilitado de Tailscale, valida su destino en Program Files, la firma y el argumento exacto `--autostart`. Solo en el inicio alternativo, en ausencia de Explorer y del cliente, puede iniciar el ejecutable firmado con los permisos del usuario. No ejecuta el acceso directo, no reproduce otras claves de Inicio ni activa el [modo desatendido](https://tailscale.com/docs/how-to/run-unattended). Un resultado 72 indica que no se pudo validar el cliente. Un resultado 0 no garantiza conectividad con el Mac.

### Primer inicio real y vuelta a Windows

El 28 de diciembre, en la cuenta habitual con autorización expresa y alimentación externa, se ensayó la retirada programada con un marcador. La tarea conservó la cadena distinta y retiró la correcta. Se activó temporalmente la directiva del usuario para el supervisor de la portátil 0.18.0. El usuario cerró sesión, volvió a entrar y confirmó que veía el panel. Se perdió el enlace con el Mac durante ese intervalo. No se pudo obtener la medida `panel` en ese primer inicio.

Explorer reapareció en la sesión nueva a las 15:35:52 y el cliente de Tailscale a las 15:35:57. El servicio de Tailscale seguía en ejecución desde antes del ensayo. `vuelta` y ambas consultas de rescate devolvieron 0 antes de retirar la directiva. Se retiraron el valor, la clave vacía y el temporizador. El panel 0.17.1 se abrió después en la misma sesión. El diagnóstico de ensayo no acreditó las superficies de escritorio de esa otra versión. Tras su cierre, la medida base volvió a pasar.

Se añadió la comprobación local limitada y se repitió el ensayo con marcador. El resultado local fue 0, se validó el cliente firmado ya instalado y el temporizador volvió a retirar el marcador. La medida `reversion` dio 0 en la misma sesión, sin acreditar todavía otra entrada con la configuración predeterminada. Se mantuvieron los ajustes de Tailscale, la configuración de arranque del equipo y el acceso de Inicio.

## Pruebas posteriores a la 0.17.1 · escritorio sin Explorer

**Cambio local del supervisor.** En la 0.17.1, Laboratorio exige una bandeja propia para confirmar un escritorio alternativo. El supervisor podía seguir dando por bueno el panel aunque faltara esa bandeja. La revisión local exige que el receptor sea único, responda y pertenezca a la copia del panel que ha lanzado el supervisor. Las tres muestras consecutivas tienen que coincidir también en la ventana de la bandeja. En el ensayo habitual, la bandeja sigue a cargo de Explorer.

Si la comprobación falla de forma sostenida, se aplica el mismo plazo de 15 segundos que para Inicio y la barra. Se solicita el cierre del panel. Una bandeja ausente o ajena por sí sola nunca autoriza a lanzar Explorer. El [rescate](src/rescue.rs) vuelve a comprobar de forma independiente el estado de Windows y la sesión antes de actuar.

**Cómo repetir las pruebas.** Con los binarios de prueba de Windows x64, en la sesión de servicio 0 y con Cometa cerrada, ejecutar las pruebas de `escritorio`, `laboratorio` y `rescate` con `--test-threads=1`. En el binario de la biblioteca usar `--include-ignored --test-threads=1 native_area::integration::`. Los procesos de prueba de bandeja comparten un escritorio temporal que no recibe entrada. La [prueba de pérdida del supervisor](src/tray_integration.rs) comprueba que un segundo proceso recibe `TaskbarCreated` y sale con código 23 sin enviar la señal de retirada, mientras la interfaz queda bloqueada. El receptor debe liberar la bandeja aunque nadie atienda la interfaz.

### Verificación del 28 de diciembre de 2026 tras reconectar la Legion

- **Windows 11 Pro x64, compilación 26300.** Pasaron 726 de 726 ejecuciones de Rust por binario, incluidas las 27 opcionales y 19 de integración. Se cotejaron los nombres con el listado de cada binario y con la 0.17.1. Se mantuvieron los 723 casos anteriores y se añadieron tres sobre la estabilidad de la bandeja, la ausencia del receptor y la pérdida del supervisor con la interfaz bloqueada.
- **Bandeja.** Los tres casos de integración de la bandeja y los dos nuevos del supervisor pasaron diez rondas adicionales. En la sesión 0, un segundo proceso identificó al receptor de prueba y descartó un identificador de proceso incorrecto. Se rechazaron dos receptores simultáneos y se volvió a reconocer el original al retirar el segundo. También se rechazó una ventana que seguía existiendo pero no atendía mensajes. Solo el binario de pruebas permite usar su propia ruta y la sesión 0 para esta comprobación. El diagnóstico normal siguió rechazando esa sesión.
- **Instalación y vuelta atrás.** Se extrajeron los datos de las versiones 0.17.0 y 0.17.1 de los ZIP y se comprobó su coincidencia con los respectivos instaladores. Las pruebas de instalación, actualización, reversión y retirada usaron destinos temporales. Antes y después, se verificaron los once archivos, manifiesto y recibo de cada instalación real. Inicio sigue apuntando a la 0.17.1 sin argumentos. Se conservaron Explorer y el arranque manual. Se retiraron los archivos de prueba de la Legion.
- **Rescate independiente.** Las tres copias de Rescate están directamente en el perfil del usuario, fuera de la carpeta del panel. Se cotejaron los cinco archivos y el manifiesto de cada versión. En la 0.17.1, `Laboratorio.exe verificar` y `equipo` devolvieron 0. Desde la sesión de servicio, las seis medidas interactivas de Laboratorio y las consultas `--comprobar` de Escritorio y Rescate devolvieron 10. Los tres rechazaron argumentos desconocidos con el código 64.
- **Mac mini.** Pasaron 540 de 540 ejecuciones de Rust, incluidas 18 de integración, siete pruebas de Node y cinco de Python. Formato y Clippy correctos para el código del Mac y de Windows. Se verificó un empaquetado temporal con siete ejecutables, tres ZIP y sus manifiestos. La revisión sigue en la rama local.

**Límite de la prueba.** Aunque se retire el receptor, si el supervisor se cierra con la interfaz bloqueada no se puede dar por recuperado el escritorio. Hace falta comprobar una [vía de recuperación independiente](RESCATE.md) y recorrer [el inicio, la vuelta y la reversión](LABORATORIO.md) con una cuenta de prueba. La cuenta habitual conserva Explorer.

## Estado de 0.17.1

**Actualización probada en una Legion Go con Windows 11 Pro x64, compilación 26300.** Se mantiene Explorer como escritorio de la cuenta y la apertura manual del panel. Se conservan las [opciones de instalación y primer uso de la 0.17.0](#estado-de-0170).

**Foco al cambiar de pantalla.** Tras un clic en «Ya hice Práctica», Windows conservaba el foco en el mismo botón nativo, reutilizado para «Oír una muestra». El dibujo ya indicaba «Continuar». Al reutilizar un control, la [vista](src/platform/view.rs) comprueba [qué control tiene el foco](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getfocus) y solo lo [devuelve a la ventana](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setfocus) si el control es suyo y el panel [está en primer plano](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getforegroundwindow). Una lectura que cambia sola, como el reloj, mantiene la acción. En la portátil corregida, la misma secuencia dejó el foco en la ventana y un solo Tab lo llevó a «Continuar». La pantalla de equipo dio 6 de 6. No se activaron el micrófono, la muestra de sonido ni una consulta al agente.

### Verificación de la 0.17.1 del 28 de diciembre de 2026

Se comprobó la revisión `f913006`. Los totales de Rust cuentan ejecuciones por binario, incluidos los módulos comunes del panel y Práctica.

| Comprobación | Resultado |
|---|---|
| Rust en la Legion | 723 de 723, incluidas 26 pruebas opcionales y 19 de integración. Coincidieron por nombre los casos previstos y los ejecutados, sin filtros ni omisiones. |
| Rust en el Mac mini | 539 de 539, incluidas 18 de integración. Formato y Clippy para macOS y Windows sin avisos. |
| Neo | Siete pruebas de Node en cada máquina y cinco de Python en el Mac. La portátil verificada devolvió `ready` al autenticar el dispositivo existente en el mini, sin enviar una pregunta. |
| Distribución | Dos empaquetados idénticos. Comprobados los tres ZIP, los siete ejecutables y las cuatro sumas externas. La verificación del instalador aceptó el original y rechazó ambas copias alteradas. Laboratorio rechazó una guía ausente y una modificada en una carpeta temporal. |
| Actualización aislada | Se usaron los dos recursos reales de las versiones 0.17.0 y 0.17.1. Se ensayaron la instalación de ambas, la vuelta a la anterior, la reactivación y la retirada de versiones activas e inactivas con un menú de prueba. |

**En la cuenta habitual.** Se confirmó una vez la actualización a la 0.17.1 en el instalador. Al terminar se cerró el diálogo sin abrir el asistente. Se lanzó el acceso directo del menú Inicio sin argumentos y se comprobó la ruta del proceso de la 0.17.1. El panel se abrió sin repetir la bienvenida, conservó la configuración anterior y salió desde Ajustes. Se comprobó el destino del acceso en lugar de buscar por el texto del menú. El árbol de accesibilidad del diálogo final solo expuso los botones en esta pasada. El resultado se verificó además en disco.

**Recuperación.** Coinciden los 13 archivos de la instalación anterior con sus sumas previas. En las dos carpetas se cotejaron los once archivos, el manifiesto y el recibo de instalación. El recibo nuevo señala a la 0.17.0. Al reabrir el instalador de la 0.17.1 se ofreció **Volver a 0.17.0**. Se cerró con **Cancelar**. La reversión efectiva solo se ejecutó en el ensayo aislado. No se cambió el arranque ni se sustituyó Explorer. No se probaron en esta entrega la voz física ni el inicio de sesión con un shell alternativo.

## Estado de 0.17.0

**Candidata local con Explorer.** La opción portátil se conserva. El instalador solo gestiona las versiones que reconoce en la carpeta de programas de la cuenta. Ningún paso activa el inicio automático, cambia de shell ni solicita permisos de administrador. Antes de sustituir Explorer queda por verificar un inicio de sesión completo en un entorno de laboratorio con recuperación independiente. La [guía de uso](LEEME.txt) explica la instalación y la retirada.

### Por qué hay dos formas de abrirlo

- El [contexto de instalación](https://learn.microsoft.com/en-us/windows/win32/msi/installation-context) de Windows distingue entre una cuenta y todo el equipo. La candidata usa un programa Win32 propio. Se resuelven por separado las [carpetas conocidas](https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid) de programas de usuario, menú Inicio e inicio de sesión. El [acceso directo](https://learn.microsoft.com/en-us/windows/win32/shell/links) solo se crea en el menú. Un acceso de arranque existente bloquea los cambios para evitar que apunte a otra copia. Hay que desactivarlo desde su versión antes de cambiarla.
- La contrapartida es que se necesita el instalador externo para desinstalar. No se registra una entrada en Aplicaciones instaladas. Para distribuir públicamente conviene revisar [registro y retirada mediante MSI](https://learn.microsoft.com/en-us/windows/win32/msi/configuring-add-remove-programs-with-windows-installer) y [firma de MSIX](https://learn.microsoft.com/en-us/windows/msix/package/signing-package-overview). Los binarios actuales carecen de firma. La suma comprueba integridad y no acredita la procedencia. Se mantienen las protecciones de Windows.
- El [instalador](src/install_main.rs) lleva el mismo inventario que la portátil. Comprueba los once archivos y el manifiesto sin extraer rutas del paquete. Sin argumentos abre un diálogo con **Cancelar** seleccionado. `--comprobar` devuelve 0 si los datos son válidos, 3 si fallan y 10 si se impide la ejecución. Los parámetros no admitidos devuelven 64. Ningún parámetro permite instalar sin confirmación.
- La [operación en Windows](src/installer_windows.rs) coteja carpetas, identidad de los archivos, versión, destino y acceso antes y después del diálogo. Prepara los archivos en una carpeta nueva, lee lo escrito y publica mediante [cambios de nombre por identificador](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_rename_info). No sobreescribe una entrada que aparezca entre los dos pasos. Si falla la publicación del acceso, puede quedar una copia verificada inactiva. Al reabrir el instalador se puede activar o retirar. Se admite el [fin de la enumeración de flujos](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex) en directorios vacíos de NTFS.
- La vuelta a una instalación previa exige que esté íntegra y coincida con el registro local de instalación. Se comprueba de nuevo el inventario en cada arranque interactivo de la copia instalada. La desinstalación se detiene ante archivos añadidos, enlaces o contenido alterado. Se conservan las preferencias, la vinculación a Neo, las otras versiones y Rescate. La 0.16.0 portátil se abre desde su carpeta.

### Cinco pasos del primer uso

Las guías de Microsoft sobre [primer uso](https://learn.microsoft.com/en-us/windows/win32/uxguide/exper-first-exper) y [asistentes](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-wizards) orientan la separación entre instalar y probar. La [guía](src/onboarding.rs) se abre en el primer uso normal de la copia instalada. También está en Preferencias y en `--configurar`. La marca `bienvenida-v1.dat` recuerda que se cerró en esta cuenta. La portátil puede abrir la guía sin escribir la marca.

1. **Bienvenida.** Se explica la copia temporal y se permite aplazar la guía. No empieza ninguna prueba de voz.
2. **Tu equipo.** Se comprueban Windows, paquete, Explorer, arranque, registro de atajos y una copia local de 32 KiB. La [prueba de almacenamiento](src/onboarding_windows.rs) usa objetos nuevos que se cierran y eliminan al terminar. Un paquete dañado exige repetir la comprobación o cerrar.
3. **Mandos y tacto.** [XInput](https://learn.microsoft.com/en-us/windows/win32/api/xinput/nf-xinput-xinputgetstate) y las [capacidades táctiles](https://learn.microsoft.com/en-us/windows/win32/wintouch/getting-started-with-multi-touch-messages) indican disponibilidad. La declaración «Ya hice Práctica» se distingue del registro de 24 controles y 10 zonas con el dedo. Al cambiar de mando se invalida la lectura previa.
4. **Voz y sonido.** Consultar el [dispositivo predeterminado](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdefaultaudioendpoint) no prueba el permiso de [micrófono](https://support.microsoft.com/en-us/windows/windows-camera-microphone-and-privacy-a83257bc-e990-d54a-d212-b5e41beba857). Escuchar una frase local, reproducir una muestra y autenticar el enlace al mini son decisiones independientes. El asistente no envía la frase ni solicita respuestas del agente.
5. **Tu panel.** El resumen diferencia resultados, declaración del usuario y pruebas omitidas. Permite abrir Apariencia o Archivos. Solo se conserva la marca de cierre. Los resultados y el texto de prueba viven en memoria.

### Cambios relacionados

- `--configurar` comprueba la ruta del proceso antes de dirigir la solicitud a una copia abierta. Si está oculta la vuelve a mostrar en la bienvenida. No interrumpe confirmaciones, edición o dictado. La navegación invalida las pulsaciones de la pantalla anterior y se descartan órdenes de sonido bajo el asistente.
- [Preferencias](src/profile.rs) conserva el formato anterior, comprueba la copia temporal y, si Windows rechaza el cambio de nombre final, restaura el original cuando su ruta sigue disponible. Si se ocupa la ruta, se conserva la copia anterior con la extensión `.previous`. El cliente de [Neo](src/neo_link.rs) vuelve a comprobar la cancelación antes de cada escritura en la tubería.
- **Optimizar panel** activa el modo ligero, suelta iconos prescindibles y reduce refrescos y miniaturas. La caché puede volver a crecer al usar la aplicación. El [conjunto de trabajo](https://learn.microsoft.com/en-us/windows/win32/memory/working-set) de un proceso varía con la carga. No se fuerza el vaciado de la memoria de otros procesos. El ahorro de batería sigue sin medir.

### Verificación de la 0.17.0 del 28 de diciembre de 2026

Código de la revisión `57e8824`, con las guías de la 0.17.0. Las cifras cuentan ejecuciones por binario. El panel y Práctica comparten código y pruebas.

| Entorno | Qué se comprobó |
|---|---|
| Mac mini | 538 de 538 pruebas de Rust, incluidas 18 de integración. Formato y Clippy sin avisos en macOS y para Windows. Siete pruebas de Node y cinco de Python. |
| Legion Go, Windows 11 Pro x64, compilación 26300 | 720 de 720 pruebas de Rust optimizadas. La lista por nombre coincide con lo ejecutado en los diez binarios de prueba, incluidas 24 opcionales y 19 de integración. Siete pruebas de Node 26.14.0 sin conexión a un agente. |
| Asistente | 14 estados en 17 tamaños de pantalla, con comprobación de foco, controles, áreas de pulsación y anuncios. Se simularon los 24 controles y las diez zonas. Una frase larga de prueba se mantiene fuera de los avisos. |
| Instalación aislada | El recurso de prueba era idéntico al del instalador. Se probaron instalación, verificación de la carpeta de arranque, retirada y repetición en rutas temporales. Para el cambio de versión se usó una anterior simulada. Se ensayaron vuelta atrás, reactivación, permisos perdidos, accesos ajenos y archivos añadidos, ausentes o modificados. |
| Repeticiones en Windows | Cinco rondas adicionales de 27 pruebas de instalación, perfiles y asistente, 135 de 135. La comprobación de carpetas reales de usuario se hizo en la batería completa y se omitió en las repeticiones. |
| Entrega | Dos empaquetados con los mismos cuatro SHA-256. En Windows, los siete ejecutables indicaron la versión correcta. Verificados 11 archivos del panel, 5 de Bandeja y 5 de Rescate, más sus manifiestos. El instalador devolvió 0 en `--comprobar`, 64 en `--silent` y 3 en dos copias con un byte alterado en la cabecera o el cuerpo de la guía. Laboratorio rechazó la guía ausente y la alterada, y aceptó la restaurada. |
| Enlace al mini | La portátil definitiva se autenticó con el vínculo existente y los permisos previstos. La comprobación devolvió `ready`. No hubo un segundo emparejamiento, pregunta al agente ni uso del micrófono. La prueba de síntesis de Windows solo escribió en memoria. |

**Prueba interactiva en la Legion.** En la primera compilación se abrió el diálogo de instalación y se eligió **Cancelar**, la opción que tenía el foco. La portátil completó las cinco pantallas. Se comprobó la vuelta desde Preferencias y la opción **Ahora no**. Al volver a invocar la copia oculta con `--configurar`, la ventana abría la pantalla principal. Se corrigió el reenvío. Con la compilación definitiva se ocultó la portátil con Esc y se volvió a invocar. Se vio directamente la bienvenida en el mismo proceso, se repitieron los cinco pasos y **Terminar** volvió al panel. **Salir del panel** cerró el proceso.

Los dos recorridos dieron **6 de 6**. Se detectaron Windows 11 Pro, 11 archivos correctos, Explorer activo, apertura manual, ambos atajos registrados y una copia local válida. La primera compilación mostró un 8 % y después un 2 % de volumen en Ajustes. Se desconoce la causa. En la repetición se leyó un 2 % tanto al entrar como al salir. No se accionó el volumen durante las pruebas. No quedaron archivos de la copia temporal, procesos del panel ni accesos nuevos en el menú o el inicio de sesión. Se verificaron también las tres portátiles anteriores.

**Instalación real después de validar la portátil.** El usuario eligió instalar la compilación definitiva para su cuenta y abrir el asistente. Coincidieron los once archivos, el manifiesto y el recibo de una instalación sin antecesora. El acceso del menú Inicio apuntaba al ejecutable instalado sin argumentos. Abrirlo recuperó el proceso oculto en la bienvenida. Tras 6 de 6 comprobaciones se probó Ctrl + Mayús + F10 y el panel se ocultó. El acceso volvió a abrir la bienvenida en el mismo proceso. Se repitieron las seis comprobaciones y se eligió «Ya hice Práctica» por la prueba física previa comunicada por el usuario. En el resumen se distinguían esa declaración y las pruebas de audio y de conexión omitidas. **Terminar** creó la marca de 22 bytes. Después de salir, otro proceso iniciado por el mismo acceso abrió el panel directamente. El inicio de sesión siguió sin acceso automático y Explorer permaneció registrado.

**Incidencia de foco.** Tras pulsar «Ya hice Práctica», el control nativo 22 conservó el foco al pasar a ser «Oír una muestra». El asistente mostraba «Continuar» como selección inicial. No se reprodujo la muestra. El cambio y su comprobación están documentados en la [0.17.1](#estado-de-0171).

**Límites.** Se comprobó el registro de Ctrl + Mayús + F8 sin pulsarlo. No se usaron el micrófono ni la salida de sonido. Se acepta provisionalmente la Práctica previa del usuario, sin atribuir al asistente un recuento físico. Los cambios de versión y la desinstalación se ensayaron en carpetas aisladas. Sigue pendiente un inicio de sesión sin Explorer y su recuperación en un entorno separado.

## Estado de 0.16.0

**Candidata portátil con Explorer.** La apertura normal es manual. El acceso directo de inicio de sesión sigue siendo opcional. En la cuenta habitual se conserva el escritorio de Windows. La [guía del laboratorio](LABORATORIO.md) especifica cómo ensayar una sustitución en un sistema aislado y comprobar la vuelta.

### Verificación del 28 de diciembre de 2026

Se comprobó la revisión `2b69cc6` en el Mac mini y en una Legion Go con Windows 11 Pro x64, compilación 26300. La pantalla de la consola permaneció bloqueada. Las pruebas nativas se ejecutaron fuera del escritorio interactivo. Las cifras cuentan ejecuciones por binario. El panel y Práctica comparten parte de la batería.

| Comprobación | Resultado |
|---|---|
| Rust optimizado en la Legion | 664 de 664, incluidas 23 opcionales y 19 de integración. Se comparó cada nombre con la lista de su ejecutable. Sin fallos, filtros ni omisiones. |
| Rust en Apple Silicon | 519 de 519, incluidas 18 de integración y las mediciones opcionales. Formato y Clippy en ambos destinos sin avisos. |
| Protección de archivos | 50 repeticiones de cuatro casos con archivos temporales en NTFS. Pasaron las 200. El lector por lotes y el de compatibilidad coincidieron en 1.101 entradas. |
| Enlace de voz | Siete pruebas de Node en cada máquina y cinco de Python en el mini. SAPI reconoció tres palabras sintetizadas en memoria. Una consulta real de texto en una sesión aislada devolvió la respuesta esperada. Se volvió a autenticar el ejecutable entregado sin hacer otra consulta. |
| Distribución | Dos empaquetados idénticos. Tres ZIP verificados en Windows, con 11, 5 y 5 archivos respectivamente, además de sus manifiestos. Los seis ejecutables declaran 0.16.0. El verificador rechazó tanto una guía ausente como otra modificada. |
| Cuenta y recuperación | `Laboratorio.exe equipo` confirmó Explorer. Tanto Escritorio como Rescate devolvieron 10 con `--comprobar` en sesión no interactiva. El simulador de bandeja aceptó siete mensajes. No se inició un ensayo de escritorio. |

En Archivos se midieron 100 aperturas por modo tras una ronda de calentamiento. El directorio contenía 512 archivos vacíos reales creados para la prueba. El fondo y los instantes de refresco se simularon a 2560 × 1600. El percentil 95 hasta preparar el primer fotograma fue de 6,32 ms a 60 Hz, 6,66 ms a 144 Hz y 8,55 ms a 144 Hz con modo ligero. Este último dibuja directamente la vista utilizable. Con animación, la primera fila admitía pulsaciones a los 133 o 125 ms del reloj simulado. Falta medir presentación, percepción táctil y consumo en la sesión interactiva.

El panel y Rescate quedaron en carpetas independientes. Se verificaron también las dos copias anteriores. No se añadió ningún acceso de arranque. La distribución es local y no está firmada.

### Archivos, tacto y preferencias

- [Archivos](src/files_ui.rs) usa una ventana grande, con accesos laterales y dos pestañas. En horizontal admite dos listas. Solo la activa admite operaciones. La otra muestra su última lectura y se vuelve a leer al activarla. El filtro normaliza una vez las etiquetas de la lista activa. La caché se invalida con cambios de carpeta, contenido, pestaña u orden. La pista opcional de recuento espera 320 ms y excluye unidades y ubicaciones redirigidas o de nube.
- En las pruebas de la compilación optimizada, una carpeta sustituida durante una búsqueda pasó una comprobación basada en nombre y fecha. Ahora se conserva el volumen y el identificador de cada objeto. El [lector](src/file_ids.rs) pide los identificadores por lotes con [FILE_ID_EXTD_DIR_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_extd_dir_info). Si el sistema de archivos no ofrece esa consulta se utiliza una lectura de atributos. Se contrasta el identificador al descender, al conservar marcas y al operar con el objeto abierto, siguiendo [FILE_ID_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info). El nombre visible nunca se transforma en una ruta para ejecutar una operación.
- [Revisión de nombres](src/file_review.rs) permite leer por páginas los elementos de un lote y sus rutas. Los caracteres sin glifo tienen indicación Unicode. El paso final de lectura vuelve a la decisión. Un aviso bloquea la pulsación que queda debajo y un cambio de lista invalida las pulsaciones pendientes.
- [Apariencia y perfiles](src/settings.rs) conservan el prefijo `v1`. La extensión `s3` añade el botón de voz, apagado de forma predeterminada. Se lee también `s2`. Los perfiles de mando solo aplican cambios después de probar los controles afectados. Las copias portátiles comparten preferencias de usuario. Guardarlas desde una versión anterior puede descartar las opciones nuevas.
- [Mantenimiento](src/maintenance_windows.rs) mide memoria privada, CPU del proceso y espacio de la unidad del sistema. Solo permite retirar duplicados idénticos de configuración, favoritos y biblioteca de más de siete días en la carpeta local del panel. Revalida el objeto y la copia vigente antes de borrar. La variación de espacio libre puede incluir escrituras ajenas. El modo ligero reduce el trabajo del panel. Falta medir el consumo de batería.

### Neo en el Mac mini

El [reconocedor y la voz de Windows](src/platform/voice.rs) usan SAPI local. El atajo R3 es opcional, solo funciona en primer plano y descarta combinaciones, desconexiones, cambios de mando y esperas demasiado largas. No registra una tecla global. La [conversación](src/neo.rs) permite descartar, editar o enviar una pregunta de hasta 120 caracteres. La única salida al agente se produce tras la revisión y una nueva confirmación. Se conserva la respuesta en la pantalla actual, con un máximo de 720 caracteres.

El [enlace de Windows](src/neo_link.rs) lanza el [cliente](src/neo-client.mjs) con el Node de Program Files, sin instalar paquetes ni mantener procesos en espera. Se ha probado con Node 26 en Windows y con OpenClaw 2026.12.22 en el mini por [Tailscale Serve](https://docs.openclaw.ai/gateway/tailscale). Cada consulta usa una sesión distinta de [Talk](https://docs.openclaw.ai/nodes/talk) con el agente principal. No se repite al reconectar. Al cancelar, el panel distingue el acuse del mini de una interrupción local. Perder la conexión no garantiza que el agente se haya detenido.

El dispositivo tiene el rol `operator` con los [permisos](https://docs.openclaw.ai/gateway/operator-scopes) `operator.read` y `operator.talk`. La pasarela puede consultar información, web y memoria de lectura, usar el modelo configurado y conservar el turno. El panel no necesita la credencial de propietario. Los datos del dispositivo quedan en `%LOCALAPPDATA%\LegionPanel\neo.dat`, protegidos con DPAPI para la cuenta de Windows. No se incluyen en el ZIP.

Desde el mini, [pair-neo.py](scripts/pair-neo.py) compara el ZIP y el ejecutable de la misma versión en la Legion antes de actuar. `status` comprueba la presencia del vínculo y `check` autentica sin enviar una pregunta. `pair` crea un dispositivo y requiere autorización previa. `probe` crea una consulta de prueba real. El programa de compilación solo ejecuta las pruebas con datos ficticios. Eliminar la carpeta del panel no revoca el dispositivo en el mini.

### Comprobaciones pendientes con la consola delante

1. Cierra Cometa, incluso en demo. Acopla los mandos y deja FPS en OFF. En `Practicar.exe` completa 24/24 sin combinar botones. En Tacto comprueba 10/10 **con el dedo**. El ratón y el lápiz solo dejan marcas. Comprueba reconexión y repetición.
2. Desde `legion-panel.exe`, prueba aplicar y descartar un tema, los dos tamaños de la ventana de Archivos, una copia entre carpetas de prueba y su cancelación. Gira la consola, comprueba los avisos, el foco y los bordes. Repite 20 veces las acciones táctiles frecuentes y registra los fallos.
3. En **Hablar con Neo**, revisa una frase sin enviarla. Después prueba una pregunta neutra, la lectura y B. Activa R3 solo si lo quieres. Comprueba la interrupción de voz, bloqueo, pérdida de red y vuelta sin reproducir respuestas tardías.
4. Con Explorer presente, ejecuta la secuencia `base → ensayo → base`. Comprueba la barra, la bandeja de otras aplicaciones, el teclado, diez reanudaciones, cinco minutos en reposo y las tasas de refresco físicas. El inicio de sesión, la retirada de Explorer y los fallos del supervisor se ensayan solo con una cuenta de laboratorio y vía independiente de retorno.

## Estado de 0.15.0

**Candidata local `daily` · Inicio de sesión opcional.** De forma predeterminada el escritorio se abre a mano. La variante `next` solo ofrece el inicio manual. Cada ZIP se identifica en la primera página de su guía. Las descargas de la portada corresponden a la 0.14.1. La candidata se probó en la Legion Go con Explorer activo. Falta comprobar la apertura automática al iniciar sesión en Windows.

| Comprobación | Resultado |
|---|---|
| Rust 1.100.1 y Apple Silicon | 465 pruebas superadas en ocho ejecutables, incluidas 18 de integración y dos mediciones de dibujo |
| Formato y análisis estático | rustfmt y Clippy sin avisos en macOS y para Windows x64 |
| Windows 11 Pro x64 en la Legion Go | 590 de 590 pruebas superadas en ocho ejecutables. Se cotejaron las 570 ordinarias y las 20 opcionales por nombre y ejecutable |
| Paquetes portátiles | 11 archivos del panel y cinco de la bandeja contrastados con sus manifiestos, más las dos sumas de los ZIP. `Laboratorio.exe verificar` detectó el cambio de un byte en una copia de la guía y aceptó la copia restaurada |

Las pruebas de vista previa y orientación EXIF que fallaban en Wine por falta de clases WinRT pasaron en Windows. También pasaron las ocho comprobaciones que requerían Windows real, incluidas las de brillo, estado de bloqueo, menú Inicio, Papelera y bandeja en un escritorio aislado. La prueba de bloqueo solo consulta el estado de la sesión.

La prueba de plegado recorre cinco cambios de altura con la barra de Windows visible y oculta en cuatro tamaños de pantalla, incluida la orientación vertical. Comprueba que se mantienen tanto el área de Inicio como el espacio para los iconos aunque Windows tarde en actualizar su área de trabajo.

**Diagnóstico.** El modo `equipo` lee la configuración de Windows. Para comprobar la sesión, ejecuta [`base`, `ensayo` y `base`](LABORATORIO.md) antes, durante y después de abrir el escritorio. Durante `ensayo` muestra Inicio con Ctrl + Mayús + F9 y deja visible la barra. Si solo se ve la barra o hay un menú superpuesto puede salir «Panel sin verificar» aunque el proceso esté abierto.

### Recorridos con datos de prueba

Se usó una compilación aparte en Wine, con una sesión y un área de trabajo simuladas, unidades temporales y una Papelera de prueba. Los recorridos no se suman al recuento anterior. Los ZIP de distribución se construyeron por separado desde el código del proyecto.

- **Inicio y barra.** En 24 transiciones, la altura de trabajo alternó entre 710 y 758 píxeles. En 605 muestras, Inicio conservó sus 1280 × 800 píxeles. Sus nueve botones mantuvieron las coordenadas y tres capturas de la superficie de Inicio coincidieron antes de plegar, con la barra plegada y después de desplegar.
- **Archivos.** Se copiaron nueve archivos entre pestañas, se movieron tres y se deshizo el traslado. También se deshizo el cambio de nombre de una carpeta con tildes. La búsqueda encontró un archivo a dos niveles. Al cambiar desde otro proceso el nombre de la carpeta visible y después restaurarlo, «Actualizar carpeta» recuperó la lista.
- **Cancelación.** En una copia de 13.000 archivos se comprobaron todos los originales y los 3.021 archivos que quedaron en la carpeta provisional. Una extracción cancelada había llegado a dejar vacío el último archivo. Tras corregirla, los 15.730 recuperables coincidieron byte por byte con el ZIP. Otra extracción se completó y se verificaron sus 20.000 archivos. «Salir del escritorio» avisó mientras había una operación en curso y permitió salir después.
- **Inicio de sesión y salida.** Se intercalaron 36 pulsaciones del interruptor con lecturas mediante F5. Un acceso ajeno conservó su contenido. Uno ilegible mostró «Estado sin confirmar». El menú «Salir o apagar» se abrió desde Inicio y Ajustes. Se eligió únicamente «Salir del escritorio». El panel independiente conservó «Salir del panel».

### Protocolo para repetir las pruebas en Windows

1. **Barra y atajos.** Plegar y desplegar con una aplicación anclada y abierta. Debe conservar una sola entrada. Comprobar que Inicio y sus iconos quedan quietos mientras las otras ventanas recuperan el espacio de la barra. Pulsar y soltar rápidamente Ctrl y Mayús en Archivos. Comprobar el brillo al abrir, subir el volumen desde silencio y verificar la salida de emergencia con Ctrl + Mayús + F11.
2. **Carpetas.** Cambiar el nombre de la carpeta visible desde otra ventana y eliminar una carpeta vacía de prueba. Verificar «Carpeta no disponible» y «Actualizar carpeta». Se vigilan los [cambios de contenido](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstchangenotificationw) y los nombres de las carpetas del nivel superior. La vigilancia de una carpeta vacía se renueva a los cuatro segundos porque Windows puede [aplazar el borrado hasta cerrar el último identificador](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-removedirectoryw).
3. **Copias y ZIP.** Cancelar durante la preparación, durante la escritura y al 99 %. Verificar los originales, el aviso y la ausencia del nombre definitivo en el destino. Comparar cada archivo recuperable con su entrada del ZIP. El panel [descarta por identificador](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle) el archivo cancelado a medio escribir. Repetir con una tarjeta extraíble y comprobar el aviso de operación en curso al intentar salir.
4. **Accesos directos.** Revisar destino y [argumentos de un acceso](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ishelllinkw-getarguments) antes de confirmar. Si el destino o los argumentos cambian durante la confirmación, o si no se pueden leer, el panel debe impedir la apertura.
5. **Inicio de sesión.** Empezar por las pruebas de [startup.rs](src/startup.rs), que usan una carpeta temporal. Para comprobar un inicio de sesión completo, usar una cuenta de laboratorio con Explorer activo. Verificar el destino del acceso, la desactivación desde Windows y la vuelta al estado inicial.

## Estado de 0.14.1

| Comprobación | Resultado antes de publicar |
|---|---|
| Rust 1.100.1 en Apple Silicon | 359 pruebas superadas, incluidas las dos mediciones de dibujo |
| Recorridos de integración | 17 en macOS y 18 en Windows, incluidos en los totales |
| Formato y Clippy | Correctos para el anfitrión y el destino Windows x64, con advertencias tratadas como errores |
| Windows 11 x64 en Legion Go | 435 pruebas superadas en los 8 ejecutables de prueba. Se incluyeron las mediciones y las consultas de solo lectura al equipo |
| ZIP principal | 11 archivos verificados con el manifiesto, incluidos 4 ejecutables |
| ZIP de bandeja | 5 archivos verificados con el manifiesto, incluido 1 ejecutable |
| Demostración de la 0.14.1 | 5.645 fotogramas de vídeo H.264 a 1920 × 1200 y 60 fps, sin pista de audio |

Las pruebas del Mac cubren navegación, almacenamiento y representación de la interfaz, además de lógica de audio, entrada, dictado y recuperación con datos controlados. El vídeo simula las respuestas del sistema. Ni la compilación ni la simulación confirman la latencia táctil, el reconocimiento de voz o la recuperación real en Windows.

## Compilación

En macOS con Apple Silicon se utilizan Rust estable con rustup, rustfmt, Clippy, Python 3.12 y LLVM-MinGW. Desde la raíz del proyecto, la primera ejecución prepara el destino, verifica el archivo del compilador, descarga las versiones fijadas por Cargo y ejecuta el proceso completo.

```sh
./scripts/windows.sh --prepare
```

En las siguientes ejecuciones basta con `./scripts/windows.sh`. El script compila para `x86_64-pc-windows-gnullvm` con `target-cpu=x86-64-v3`. Los programas se ejecutan sin elevar permisos. El empaquetado excluye las rutas de compilación del usuario y fija las marcas de tiempo de los ZIP.

- [windows.sh](scripts/windows.sh) comprueba formato, pruebas y Clippy. Si hay Node, incluye las pruebas del cliente de Neo. El emparejamiento tiene pruebas locales en Python 3.12. Compila las pruebas para Windows sin ejecutarlas y genera los seis ejecutables de los ZIP. El séptimo ejecutable, el instalador completo, se construye durante el empaquetado.
- [package.py](scripts/package.py) comprueba la arquitectura PE, el subsistema, las versiones, los iconos en diez tamaños, las API importadas y los manifiestos. Genera en `dist` tres ZIP para el panel, la bandeja de prueba y el rescate independiente, además del instalador externo. Cada entrega tiene su suma SHA-256 externa y su inventario interno. La distribución principal incluye [Laboratorio.exe](LABORATORIO.md), que permite comprobar la integridad de sus once archivos con la [función de hash de Windows](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcrypthash).
- Distribuye solo el instalador de `dist`. Una compilación ordinaria de Cargo genera un ejecutable sin carga útil. El empaquetador escribe `legion-panel.payload`, compila `instalar` con `bundled_setup` y verifica que contiene exactamente una copia de ese recurso. Para ensayar la instalación en Windows, coloca el recurso al lado del ejecutable de pruebas de la biblioteca, define `LP_TEST_PACKAGED=1` solo en ese proceso y ejecuta las pruebas `installer::windows::tests` con `--include-ignored --test-threads=1`. Revisa que el recurso coincide con el de la entrega. Para incluir la versión anterior en el ensayo de actualización, añade junto al mismo binario su recurso íntegro con el nombre `legion-panel-previous.payload` y define `LP_TEST_PREVIOUS_VERSION=0.18.0` en la prueba de la 0.19.0. Sin esa variable se usa una versión anterior simulada. Los destinos de estas pruebas son carpetas temporales. La comprobación de carpetas reales de usuario es de solo lectura.
- [verify-windows.ps1](scripts/verify-windows.ps1) comprueba la distribución principal una vez extraída. Es opcional y no modifica la política de ejecución. [create-shortcut.ps1](scripts/create-shortcut.ps1) solo se utiliza si se desea crear o retirar un acceso directo.

En macOS, el primer comando incluye las mediciones de dibujo y apertura. El segundo mide la composición a 2560 × 1600 con optimizaciones. El tercero crea y retira una carpeta temporal con 512 archivos vacíos y mide aperturas simuladas de Archivos. Los tiempos dependen del equipo.

```sh
cargo test --locked --all-targets -- --include-ignored
cargo test --release --locked --lib -- --ignored --nocapture time_to_draw
cargo test --release --locked --lib -- --ignored --nocapture file_window_open_cost
```

Si la configuración global de Cargo comparte el `build-dir`, los árboles de trabajo del mismo repositorio mezclan sus artefactos. Antes de cualquier orden de Cargo, desde la raíz de cada árbol, dale uno propio.

```sh
export CARGO_BUILD_BUILD_DIR="$PWD/target/iso-build"
```

En Windows x64, la ruta de desarrollo con Visual Studio, el SDK de Windows y `rc.exe` en el PATH queda pendiente de validación. En un equipo de prueba, sin elevar permisos y con Cometa cerrada, usa `cargo test --locked --all-targets` y `cargo build --locked --release`. No actives las pruebas ignoradas en bloque en Windows. Algunas consultan dispositivos reales.

## Imágenes y vídeo

El [ejemplo de vista previa](examples/preview.rs) funciona en el Mac con FFmpeg en el PATH. Las tres modalidades siguientes crean sus propios datos, iconos y paisajes. No necesitan una grabación de pantalla, un dispositivo de audio ni una biblioteca de aplicaciones real.

```sh
cargo run --locked --release --example preview -- --gallery target/gallery
cargo run --locked --release --example preview -- --workspace target/workspace
cargo run --locked --release --example preview -- --demo target/demo
```

La opción `--workspace` crea las vistas de Archivos, preferencias, pruebas del mando, espacio y Neo con datos de ejemplo. La galería incluye el teclado sin mando, la posición vertical, el alto contraste, la revisión de frases largas y los pasos para renombrar, pegar y mover una foto. El vídeo recorre las transiciones de la interfaz. Para la portada se convirtieron las imágenes a WebP y se extrajo una secuencia corta de búsqueda. El icono del proyecto se genera a partir del mismo [dibujo](resources/mark.rs) que el de Windows. La [imagen de la bandeja de prueba](assets/tray-windows.png) procede de la salida BMP de `Bandeja.exe ver --vista` en la Legion.

## Dónde está cada función

| Función | Código y comportamiento |
|---|---|
| Entrada | [input.rs](src/input.rs) convierte cuatro ranuras XInput en acciones. Exige reposo al conectar, cancela combinaciones y confirma al soltar A o B. [practice.rs](src/practice.rs) permite comprobar el mando y las zonas de toque. |
| Interfaz | [layout.rs](src/layout.rs) calcula la geometría. [ui.rs](src/ui.rs) genera caras, zonas de interacción y nombres accesibles. [stage.rs](src/stage.rs) anima por tiempo y repinta las regiones que cambian. [view.rs](src/platform/view.rs) muestra la composición y las miniaturas de Windows. |
| Inicio y barra | [home.rs](src/home.rs) dibuja los temas y favoritos. [dock.rs](src/dock.rs) adapta la barra al espacio y a los seis accesos opcionales. [El adaptador de Windows](src/platform/dock.rs) negocia una [AppBar](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars) y vuelve al modo flotante si la reserva no se refleja en el área de trabajo. |
| Biblioteca | [library.rs](src/library.rs) guarda el orden, la vista y las aplicaciones ocultas por identidad. [launch.rs](src/launch.rs) resuelve las entradas de Inicio. En el escritorio supervisado abre las seis carpetas conocidas dentro de Archivos y puede [activar una aplicación empaquetada](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-iapplicationactivationmanager-activateapplication) por su identificador sin pasar argumentos. [icons.rs](src/platform/icons.rs) intenta obtener la imagen de Windows y usa un símbolo si no está disponible. |
| Archivos | [files.rs](src/files.rs) consulta la carpeta elegida y omite rutas de red, puntos de reanálisis y entradas ocultas o de sistema. [file_ops.rs](src/file_ops.rs) vuelve a comprobar el destino y rechaza sobrescrituras. Una lista llega a 20.000 elementos o a los que se lean en los 3 segundos siguientes a la primera respuesta del disco, y una copia, a 100.000. El límite de niveles es 24. La pestaña inactiva conserva su ubicación, filtro, orden, fila y lo que se haya marcado, también con el panel oculto. Al volver, el panel consulta de nuevo la carpeta. La que está a la vista se vigila con [FindFirstChangeNotificationW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstchangenotificationw), salvo en las unidades que no son la de Windows, porque impediría retirarlas. La búsqueda en subcarpetas es un nivel más de la ubicación. Recorre las más cercanas primero, sin índice, durante 8 segundos o hasta 20.000 resultados, y cada uno guarda la carpeta en la que está. Los resultados son de solo lectura. |
| Unidades | Cada una se reconoce por su [nombre de volumen](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-volume) y su número de serie, porque otra puede ocupar la misma letra. Se escribe en todas, menos en el primer nivel de la de Windows, en `Users` y en lo que hay en `Windows` y `Program Files`. Documentos, Escritorio y las demás [carpetas que Windows busca en un sitio fijo](https://learn.microsoft.com/en-us/windows/win32/shell/known-folders) no se mueven, renombran ni borran, porque el panel no le avisa del cambio como hace Explorer. Los USB y las tarjetas no tienen Papelera y el panel no borra para siempre. Un disco dormido tiene 20 segundos para responder. En FAT y exFAT el identificador de un archivo depende de su sitio, así que se vuelve a leer después de moverlo para poder deshacerlo. |
| Copias y deshacer | [file_ops.rs](src/file_ops.rs) cuenta los bytes copiados y limita el indicador al 99 % hasta completar la operación. Duplicar valida el nombre de la copia sin sustituir el original. Antes de escribir comprueba que en FAT32 ningún archivo pasa de 4 GB y que cabe todo, contando los bloques enteros que ocupa cada archivo: en una tarjeta exFAT, miles de archivos pequeños ocupan mucho más de lo que suman. Una interrupción puede dejar una carpeta de copia incompleta. Para deshacer, se comprueban las identidades de las dos carpetas y del elemento, y que el nombre inicial siga libre. Varios elementos son una lista de las mismas operaciones, con las mismas comprobaciones en cada una, y se deshacen desde la última. |
| Extraer todo | [zip.rs](src/zip.rs) lee el ZIP y [file_ops.rs](src/file_ops.rs) escribe lo que sale en una carpeta provisional junto a él. Admite ZIP64 y los métodos sin comprimir, Deflate y Deflate64. Se conserva la fecha de cada archivo y se le pone la marca de Internet si el ZIP la tenía. Una sola carpeta con el nombre del ZIP no se mete en otra. |
| Vista previa | Los textos se leen como UTF-8 y se limitan a 4 KiB. [media.rs](src/media.rs) comprueba la estructura básica de PNG y JPEG y solicita al decodificador de Windows una imagen orientada de hasta 1.024 píxeles por lado. El máximo de entrada es de 16 MiB, 40 megapíxeles y 8.192 píxeles por lado. |
| Sonido | [mixer.rs](src/mixer.rs) lee las sesiones de la salida multimedia. Comprueba el dispositivo, el proceso y el [identificador de instancia de audio](https://learn.microsoft.com/en-us/windows/win32/api/audiopolicy/nf-audiopolicy-iaudiosessioncontrol2-getsessioninstanceidentifier) antes de aplicar cambios. La lista se actualiza a petición para que una fila no cambie de aplicación bajo el dedo. |
| Bandeja | [area.rs](src/area.rs) usa los controles accesibles que ofrece Explorer. [native_area.rs](src/native_area.rs) contiene el receptor del escritorio alternativo. Ambos comprueban la identidad de la aplicación antes de actuar. [Bandeja.exe](BANDEJA.md) prueba por separado la recepción de iconos en un escritorio Win32 temporal, sin cambiar al usuario de escritorio. |

### Teclado y dictado

El [estado del teclado](src/keyboard.rs) y las [teclas visibles](src/keyboard_ui.rs) son comunes a los dos modos. Dentro del panel hay un campo editable. La [ventana flotante](src/platform/floating.rs) se abre sin tomar el foco y no conserva una copia del texto del destino.

- La ventana utiliza [GUITHREADINFO](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-guithreadinfo) para identificar el control y, cuando existe, el rectángulo del cursor de texto. Elige un borde al abrirse y respeta los cambios manuales.
- Antes de [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput), comprueba la sesión, ventana, proceso, hilo, control y modificadores. Una escritura parcial no se reintenta. Windows puede cambiar el foco entre la comprobación y el envío. Los controles de contraseña clásicos se rechazan, pero una vista web puede alojar varios campos en un solo control. Evita cualquier dato sensible.
- El [dictado](src/platform/voice.rs) solicita un reconocedor privado SAPI solo al pulsar el micrófono. Da preferencia al español de España, utiliza la [entrada de audio](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/ee413281%28v%3Dvs.85%29) predeterminada y activa [una gramática de dictado](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/ee413306%28v%3Dvs.85%29). Un intento dispone de 15 segundos, incluida la preparación. El motor y el acceso al micrófono dependen de la instalación de Windows.
- El resultado requiere una confirmación aparte. Se descartan los controles, caracteres invisibles incompatibles y glifos que no se pueden mostrar en la revisión. El límite es de 32 caracteres en búsquedas y 120 en nombres y aplicaciones externas. Las frases tardías o canceladas no se insertan.
- El teclado no lee ni escribe en el portapapeles. La aplicación no guarda el audio ni un historial del dictado. La aplicación de destino sí recibe el texto que confirmes. Las preferencias se guardan en `%LOCALAPPDATA%\LegionPanel`, en `appearance.txt`, `favorites.txt` y `library.txt`.

## Barra de Windows y copias

**La barra de tareas se tapa, no se oculta.** En el ensayo, [una ventana propia](src/platform/cover.rs) se coloca sobre la barra de Explorer y la barra del panel ocupa su sitio. No se cambia ningún ajuste de Windows: la ventana desaparece con su proceso, también si falla, y la barra sigue ahí. Una barra de Windows que se oculta sola no se tapa. Con varias pantallas, Inicio y la barra del panel se quedan en la principal. Ninguno de esos dos casos se ha probado en un equipo real.

**La copia no depende del panel.** Copiar, Duplicar y Extraer todo corren en un `Job::background` de [shell.rs](src/platform/shell.rs), sin ventana, sesión ni plazo: ocultar el panel o bloquear no las detiene. Las cortan la cancelación, Cometa y la salida del proceso. El hilo pide `SetThreadExecutionState` para que Windows no suspenda el equipo; la pantalla puede apagarse. Se escribe en «Copia incompleta - …» o «Extracción incompleta - …» y se renombra al acabar, para que un apagado no deje un archivo a medias con el nombre definitivo. Los demás cambios se cancelan al ocultar el panel. Su resultado se guarda y se cuenta al volver, y lo que ya se había hecho se puede deshacer.

**El ZIP se lee con código propio.** El `tar.exe` de Windows habría bastado, pero las versiones de libarchive 3.8.6 a 3.8.10 [se saltan los archivos](https://github.com/libarchive/libarchive/issues/3063) cuyo nombre no cabe en la página de códigos del sistema, como los que llevan un emoji, y en octubre de 2026 se corrigió un fallo que le hacía [escribir fuera de la carpeta](https://msrc.microsoft.com/update-guide/vulnerability/CVE-2026-69968). Tampoco pone la marca de Internet a lo que extrae. Los 7z, RAR y tar se quedan fuera por no añadir dependencias.

- Quien hizo el ZIP decide lo que dice, así que ningún dato suyo reserva memoria. Ningún archivo escribe más de lo que declara y todos se comprueban con su CRC-32.
- Los nombres se limpian antes de usarlos: `..` y los caracteres reservados pasan a ser `_`, y los nombres de dispositivo reciben uno delante. Nunca se crean enlaces.
- El índice se entiende entero antes de escribir nada. Ahí se rechazan las contraseñas, los métodos desconocidos y la falta de espacio, que cuenta también las carpetas.
- La marca de Internet se pone antes de escribir el contenido. Así la lleva también un archivo que se queda a medias o que falla su CRC-32, que puede acabar en la Papelera con todo dentro.
- Si el antivirus tiene cogido algo de la carpeta, Windows no deja cambiarle el nombre. Se insiste durante cinco segundos, también al copiar carpetas. Si aun así no puede, se queda como «Extracción incompleta - …» con todo dentro.

## Pruebas en la Legion Go

### 0.15.0 · daily · 28 de diciembre de 2026

Windows 11 Pro x64, compilación 26300, con Explorer y StartAllBack. Se probaron compilaciones sucesivas de la candidata. El paquete se abrió desde una carpeta temporal sin cambiar el inicio de sesión. Se usaron el árbol de accesibilidad y medidas de las ventanas y del disco. Las pruebas interactivas se contabilizan aparte de las automáticas.

- **Paquete.** Se verificaron los dos ZIP y sus 16 archivos. En copias de prueba, `Laboratorio.exe verificar` rechazó una guía modificada o ausente y cuatro manifiestos incorrectos. Aceptó los archivos restaurados. Las seis medidas interactivas devolvieron 10 en la sesión de SSH.

En la primera ronda, antes de ajustar los anuncios de accesibilidad, se midieron estas operaciones.

- **Ventanas y salida.** `base`, `ensayo` y la vuelta a `base` dieron 0. Se probó la salida normal desde «Salir del escritorio» y la de emergencia con Ctrl + Mayús + F11. Al salir volvió la ventana inicial, el proceso de Explorer se mantuvo y no quedaron procesos del panel. «Abrir al iniciar sesión» se consultó sin activarlo.
- **Barra.** En tres ciclos la altura disponible para las aplicaciones pasó de 1454 a 1516 píxeles al plegar y volvió a 1454 al desplegar. Inicio conservó sus 2560 × 1600 píxeles y la posición del botón de salida. En 1.558 muestras de doce puntos del borde inferior no se detectó la barra de Windows por delante. El atajo del panel respondió a seis pulsaciones. La medida del brillo coincidió con la lectura de Windows.
- **Archivos.** Un archivo nuevo apareció en el primer sondeo, antes de 0,9 s. Al cambiar desde otro proceso el nombre de la carpeta abierta, apareció «Actualizar carpeta». Tras recuperar el nombre y pulsar el botón, se recuperó la lista. Tres marcas se conservaron al cambiar de pestaña y al ocultar y volver a abrir Archivos. Las tres copias y el archivo devuelto desde la Papelera coincidieron con los originales por SHA-256. Se pasó de una vista previa de PNG a otra y se volvió a la lista.
- **Cancelar una copia.** En dos intentos con una carpeta de 20.000 archivos se canceló durante la preparación y tras regresar desde «Ver progreso». Esc dejó la operación en marcha. Los 14 y los 3.467 archivos de las dos carpetas incompletas coincidieron en contenido y fecha con los originales. Ninguna llegó a recibir el nombre definitivo.
- **ZIP.** Se contrastaron el nombre y el contenido de cada archivo de cinco extracciones. Funcionaron las tildes de macOS, las carpetas vacías, la carpeta raíz única y los nombres repetidos o reservados. El segundo intento creó una carpeta con «(2)». El ZIP con contraseña fue rechazado sin dejar carpeta. La extracción de 20.000 textos en 200 carpetas tardó 18,1 s. «Volver» mantuvo el trabajo en marcha. Los 20.024 archivos de las cinco extracciones coincidieron con lo previsto.

Después de corregir las lecturas de accesibilidad se repitieron los recorridos afectados.

- **Navegación.** En una búsqueda en subcarpetas, «Ir a su carpeta» dejó el archivo encontrado como única «Fila actual». Esc devolvió la misma posición en la búsqueda. Al marcar el segundo de seis textos y pasar al tercero, el segundo se siguió anunciando como marcado y solo el tercero como actual. En la raíz de la unidad de Windows, «Volver» anunció «Solo lectura · Puedes copiar a tus carpetas».
- **Cancelar una extracción.** Se canceló una segunda extracción de 20.000 textos durante la escritura. El último progreso leído antes de pulsar fue del 25 %. Los 7.919 archivos enviados a la Papelera coincidieron con los de la extracción completa en ruta relativa, SHA-256 y fecha de modificación. Ninguno estaba vacío. Se comprobó que el ZIP de entrada seguía intacto y que el destino definitivo no existía.
- **Salida normal.** «Salir del escritorio» devolvió el foco a la ventana inicial y la barra a Explorer. La comprobación `base` devolvió 0. No se modificaron las preferencias ni el inicio de sesión. Windows detectó un mando XInput. No se pulsaron sus botones.

Tras corregir la pérdida de posición se comprobó también la salida durante una copia.

- **Copia en curso.** Se empezó a duplicar la carpeta de 20.000 textos. Esc volvió a la lista con la copia al 5 %. «Salir del escritorio» mostró «Hay una copia en curso. Espera o cancélala antes.» y mantuvo la sesión. Al volver a Archivos se eligió otra fila. El progreso indicaba un 35 % antes de pulsar «Cancelar copia». La fila elegida se conservó al recargar la lista. Los 7.616 archivos de la copia incompleta coincidieron con los originales por ruta, SHA-256 y fecha. El destino definitivo no llegó a crearse. El siguiente intento de salida funcionó y `base` devolvió 0.
- **Panel independiente.** Al ocultarlo con Ctrl + Mayús + F10 y volver a abrir el ejecutable, la segunda instancia salió en 108 ms con código 0 y la primera recuperó el foco con el mismo proceso. «Salir del panel» lo cerró con un solo clic, sin abrir el menú de salida del escritorio.
- **Práctica.** El estado indicaba «Mando 1». Con el ratón se marcaron las seis tarjetas, se repitió la tercera y se pulsaron los cuatro botones laterales. El borrado devolvió las seis tarjetas al estado inicial. En esta primera ronda el árbol de Windows omitía las marcas de los laterales y el total de zonas.

#### Variante de inicio manual `next`

- **Escritorio.** Las medidas `base`, `bandeja`, `ensayo` y `base` devolvieron 0. El diagnóstico encontró tres botones de aplicaciones. Ctrl + Mayús + F11 devolvió la barra, el área de trabajo y la ventana original. El proceso de Explorer se mantuvo.
- **Favoritos.** Al pasar tres veces de Inicio a una aplicación anclada que ya estaba en uso, 55 lecturas de la barra con la aplicación delante dieron un solo botón para ella. En 28 lecturas con Inicio delante, el favorito estaba en Inicio. La segunda ventana de la clase `LegionPanel.Strip.v1` es el [fondo](src/platform/cover.rs) que cubre la barra de Windows. Solo la [barra del panel](src/platform/dock.rs) tenía botones.
- **Entrada simulada.** Se abrió Bandeja con ocho clics y ocho toques inyectados. No se perdió ninguno. Desde que se soltó el botón hasta detectar la ventana visible pasaron de 35 a 53 ms con ratón (mediana de 41,5 ms) y de 35 a 50 ms con toque simulado (mediana de 39 ms). Falta medir la respuesta de la pantalla táctil física y el tiempo hasta el primer fotograma visible.
- **Archivos.** En la raíz de la unidad de Windows, «Volver» expuso el aviso de solo lectura. Tras pulsar la flecha abajo, «Fila actual» pasó a la fila siguiente y desapareció de la primera.
- **Posición tras extraer.** En la primera prueba con un ZIP cifrado, Archivos volvió a la primera página tras el aviso de contraseña. Una [prueba de regresión](src/platform/shell.rs) reprodujo el salto al reordenar una lista. Tras la corrección, el ZIP quedó seleccionado en la tercera página en dos intentos, sin crear carpeta. Entre ambos se extrajo otro ZIP. La selección pasó a la carpeta nueva «Solo (2)» en la segunda página y se mantuvo al entrar y volver con Esc. Se comprobaron los nombres y los contenidos de los dos archivos de la carpeta original y de la nueva.

#### Práctica en las dos variantes

- **Contador de Tacto.** En la versión manual se observaron las zonas 1 a 5 marcadas tras tocar la pantalla. En sesiones nuevas con el ratón, el contador que anuncia Windows avanzó de 0 a 10 en las dos variantes al pulsar las seis tarjetas y los cuatro laterales. Repetir una pulsación no sumó otra marca. «Borrar las marcas» restableció el contador y las diez zonas. En la versión manual también se marcó solo «Elegir». Al pasar a Mando se ocultaron las marcas y al volver a Tacto se conservó esa única selección. `Laboratorio.exe verificar` y `base` devolvieron 0 antes y después en ambas variantes.

Falta recorrer las diez zonas con los dedos y probar los mandos físicos, una barra de Windows sin personalizar, una tarjeta de prueba y el inicio de sesión real. Para probar la recuperación sin Explorer se necesita una cuenta aislada.

### 0.14.1 · Pruebas en pantalla

Se utilizaron clics y teclas remotos con Explorer activo y una carpeta creada para la prueba. El resultado se leyó en el árbol de accesibilidad y en el disco, sin capturas. No se midió el aspecto visual ni el tacto.

- **Cancelar una copia.** En la primera candidata, pulsar «Cancelar copia» al 18 % no detuvo una copia de 12 GB, que terminó completa. El porcentaje formaba parte del nombre del botón y cada cambio de nombre descartaba la pulsación en curso. El reloj, la batería, el volumen y el brillo tenían el mismo problema. Las lecturas que cambian solas se comparan ahora aparte de la orden. Una [prueba nativa](src/platform/view.rs) reproduce el fallo con el código anterior. En la versión publicada se cancelaron una carpeta y un archivo con el ratón, con una pulsación de 150 ms y con Esc. El origen conservó su tamaño y el destino quedó sin el archivo. Al cancelar la carpeta queda en el destino una «Copia incompleta», que el panel pide revisar.
- **Archivos.** Anterior y Siguiente cambiaron de foto y de texto. Se duplicó una foto, con el mismo SHA-256. Se movió un archivo a la otra pestaña, se copió una carpeta con su contenido y se renombró un documento con el teclado del panel. Ctrl + Z deshizo el traslado y el cambio de nombre.
- **Ventanas.** Con una ventana maximizada, sus acciones ofrecieron las dos mitades. La aplicación de prueba confirmó que sus bordes coincidían con cada mitad del área útil.
- **Diagnóstico.** «Estado del escritorio» numeró tres lecturas seguidas, con el botón Actualizar y con F5.
- **Supervisor.** Sin `legion-panel.exe` mostró un aviso y devolvió 14. Explorer conservó el mismo proceso. En todas las salidas volvió a quedar delante la ventana inicial y `Laboratorio.exe base` devolvió 0.

### 0.14.0 · Sin pantalla

Se utilizaron Windows 11 Pro x64, compilación 26300, con la consola bloqueada, y una conexión de pruebas en la sesión 0. Explorer se mantuvo activo. Se trabajó con archivos creados para las pruebas.

- En una copia de un árbol de carpetas se interrumpió la transferencia al llegar a la mitad y se comprobó el origen. Para deshacer se probaron cambios del archivo, sustitución de la carpeta de origen y colisión de nombres.
- El decodificador de Windows aceptaba la cabecera de un PNG incompleto. La comprobación previa ahora rechaza esa muestra. Se verificaron también un PNG completo y la rotación EXIF de una foto JPEG.
- Dos procesos intercambiaron iconos en un escritorio privado sin entrada mediante [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw). La [prueba del receptor](src/tray_integration.rs) comprobó ocho operaciones de Windows, incluidos cambios de visibilidad, de dibujo y de identidad y un alta y una baja desde una ventana de mensajes.
- El supervisor detectó la pérdida de la ventana de Inicio aun con el panel respondiendo. La señal de salida también retiró el receptor de iconos antes de que terminase el proceso con la interfaz bloqueada. Las pruebas de espera, salida y pérdida de procesos utilizaron ventanas ocultas de prueba. No cambiaron el inicio de sesión.
- Se contrastaron los dos ZIP con sus sumas y los archivos con ambos manifiestos. Windows bloqueó la ejecución de `verify-windows.ps1`. Sin cambiar esa política, `Laboratorio.exe verificar` aceptó el paquete original y rechazó un archivo modificado, un archivo ausente, una entrada repetida y un manifiesto vacío. La comprobación de equipo identificó Explorer. Las seis medidas interactivas y `Escritorio.exe --comprobar` devolvieron 10 en la sesión 0. El supervisor sin argumentos y `Bandeja.exe comprobar` también rechazaron esa sesión. El panel, su entrada de ensayo y Práctica terminaron sin abrir una interfaz. El verificador rechazó `--guardar` en los dos modos de solo lectura.

Con el perfil de lanzamiento se midió el dibujo de Inicio en memoria. Cada orientación se inició con la caché de Inicio vacía y se midieron 100 cambios de selección.

| Orientación | Primer dibujo | Mediana al cambiar la selección | Percentil 95 |
|---|---:|---:|---:|
| Horizontal, 2560 × 1600 | 32,70 ms | 2,16 ms | 2,37 ms |
| Vertical, 1600 × 2560 | 36,12 ms | 2,93 ms | 4,24 ms |

La prueba de [transiciones](src/stage.rs) recorrió siete pasos a 2560 × 1600. Se conservó el tiempo mínimo de cada fotograma en cinco pasadas. El promedio de dibujo por transición estuvo entre 0,2 y 1,9 ms por fotograma. Esta medida excluye la construcción de la vista, la presentación en pantalla y la latencia táctil.

### 0.14.0 · Pruebas en pantalla

Se utilizaron clics y teclas remotos con Explorer activo. `Laboratorio.exe` validó el paquete, el equipo, el estado inicial, tres botones compatibles de bandeja y la sesión supervisada. Se abrió Archivos con Ctrl + Mayús + F7. La salida desde Inicio y Ctrl + Mayús + F11 cerraron el panel y el supervisor. Explorer conservó el mismo proceso. En una pasada quedó delante el escritorio en vez de la ventana original.

El teclado flotante escribió «añ» en una aplicación de prueba y mostró la tecla de dictado. La prueba dejó el micrófono apagado. Tras restaurar la ventana maximizada, la aplicación confirmó que sus bordes coincidían con cada mitad del área útil.

Una foto se abrió con sus dimensiones correctas, pero al pulsar dos veces «Vista previa siguiente» la imagen seguía siendo la misma. El clic activaba el repintado del botón y la comprobación de movimiento descartaba la orden. El árbol de accesibilidad tampoco identificaba la foto. La 0.14.1 comprueba que la tarjeta esté en su posición, admite la animación del botón y comunica los metadatos visibles del elemento, sin exponer el texto de los documentos.

### Recorridos interactivos anteriores · 0.13.0 y 0.13.1

Se probó una Legion Go 8APU1 con Windows 11, compilación 26300, y Explorer activo. Las pruebas interactivas utilizaron clics y teclas remotos. Las de archivos usaron un árbol temporal y las de audio, dos sesiones silenciosas de una misma aplicación de prueba. Las mediciones de dibujo se ejecutaron por separado. La primera pasada se hizo con la 0.13.0. Las correcciones se verificaron en las candidatas de la 0.13.1.

- **Archivos.** En la 0.13.0 fallaban dos de las 358 pruebas de Windows. Al dar el nombre definitivo a la copia, Windows devolvía el error 32 de uso compartido. La 0.13.1 permite compartir escritura sobre el directorio de destino mientras impide que se renombre. Se conservan las comprobaciones del origen y la prohibición de sobrescritura. Se probó «Pegar aquí» en una carpeta vacía. Cancelar dejó la carpeta vacía y permitió repetir la acción. Tras copiar, crear una carpeta, renombrar dos elementos y mover un archivo se verificaron cuatro archivos por SHA-256 y ocho directorios, incluida una subcarpeta vacía.
- **Confirmaciones.** Una lectura iniciada justo después de una escritura podía caducar si el reloj del fotograma era anterior a la lectura. Cada consulta usa ahora la hora de la propia comprobación. Tras crear, renombrar, copiar y mover, la lista mostró el resultado sin volver a entrar en la carpeta. Los avisos también aparecieron en el árbol de accesibilidad de Windows.
- **Entrada.** En Practicar, los clics activaron las diez zonas. En el panel se probaron búsqueda, tildes, mayúsculas, símbolos, selección, borrado y deshacer. En una aplicación de prueba, el teclado flotante escribió «ñá», movió el cursor y dejó «á» al borrar. Cambiar de campo cerró el teclado y el campo de contraseña clásico rechazó su apertura.
- **Dictado.** Con el motor español instalado se comprobó la activación del micrófono, la revisión y el descarte sin modificar el campo. No se midió la precisión lingüística.
- **Audio.** El mezclador distinguió dos sesiones del mismo proceso. La primera pasó del 100 % al 95 % y de nuevo al 100 %. Se silenció y se reactivó. La aplicación de prueba confirmó que la segunda sesión mantuvo el nivel y el estado de silencio durante todo el recorrido. La 0.13.1 excluye los procesos de otras sesiones y el motor de audio de Windows.
- **Barra.** Con la barra activada los tres favoritos directos ya estaban en la primera lectura a los cuatro segundos, sin abrir el panel. Se mantuvieron a los diez segundos. El área útil inicial era de 2560 × 1516. Con la barra desplegada quedó en 2560 × 1370. Al plegarla se recuperaron los 146 píxeles y quedó un solo botón flotante. Al desplegarla se recuperaron los controles y la reserva. Al salir volvió el área inicial. Las preferencias de prueba recorrieron los cinco temas y conservaron su valor original al completar el ciclo. Al quitar y recuperar Música en la personalización se comprobó también el cambio en la barra visible.
- **Biblioteca.** La primera página mostró nueve iconos de aplicaciones. Se ocultó una de las 35 entradas, se modificó el orden y se descartaron los cambios. También se retiró un favorito y se descartó la edición. Volvieron las 35 entradas y los seis favoritos en su orden original. En la primera fila visible se comprobó que no aparece la acción redundante de moverla al primer puesto.
- **Iconos de Windows.** La Legion expuso tres botones virtuales directamente en la barra de herramientas de notificación de Explorer. Se reconocieron los tres, también al refrescar. La biblioteca de prueba cargó 50 imágenes de Windows y seis símbolos internos para sus 56 entradas. La identificación se repitió al plegar, desplegar y salir. No se pulsaron iconos de aplicaciones ajenas. Como los [identificadores de UI Automation](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationelement-getruntimeid) pueden reutilizarse, el panel comprueba de nuevo el proceso, el control visible y sus datos antes de solicitar una acción.
- **Bandeja independiente.** El ensayo nativo con un segundo proceso aceptó siete operaciones y rechazó cero. Se vieron dos iconos y se confirmó una selección. La [prueba aislada](BANDEJA.md) utiliza iconos de prueba. La compatibilidad con aplicaciones arbitrarias sigue pendiente.
- **Escritorio.** El diagnóstico respondió con código 0 antes y después del ensayo. Se verificó el regreso directo a Inicio desde Biblioteca y Archivos. Tanto la salida normal como Ctrl + Mayús + F11 dejaron el mismo proceso de Explorer.

Con el perfil de lanzamiento a 2560 × 1600, el primer dibujo de Inicio tardó 40,69 ms. La mediana de 100 cambios de selección fue de 2,28 ms y el percentil 95 de 3,02 ms. Estos tiempos miden la composición en memoria sin presentación en pantalla ni latencia de entrada.

### Recorrido para repetir en otra consola

Usa una sesión local desbloqueada, con Explorer y las protecciones de Windows activos. Cierra Cometa antes de abrir cualquier programa del paquete. Usa solo contenido de prueba.

1. **Entrada.** En Práctica verifica sticks, gatillos, cruceta y tacto. Prueba la orientación vertical, el alto contraste y las animaciones reducidas. Comprueba que tocar y soltar fuera de una tecla no la activa.
2. **Panel.** Abre Biblioteca, busca «música», borra y deshaz. En una carpeta de prueba dicta un nombre, descártalo y repite. La carpeta debe aparecer solo tras la confirmación final.
3. **Flotante.** Abre un documento en blanco, acerca el cursor a la parte inferior y pulsa Ctrl + Mayús + F8. Prueba «¡Qué día!» y mueve el teclado. Durante una segunda frase cambia de ventana. Comprueba que el resultado se descarta y que la nueva ventana queda intacta.
4. **Voz.** Comprueba permisos denegados, falta de motor, silencio y cancelación. Prueba también el botón de teclado de Windows. Ningún fallo debe dejar un micrófono activo ni pulsar Intro.
5. **Sonido.** Con dos aplicaciones reproduciendo, cambia el volumen de una y silencia la otra. Verifica los niveles en Windows. Cambia la salida y actualiza la lista. Ninguna acción pendiente debería aplicarse a una sesión nueva.
6. **Barra.** Activa y desactiva los accesos, comprueba los iconos reales, maximiza una ventana y verifica el espacio útil al reservar, plegar y salir. Repite al bloquear y desbloquear la sesión.
7. **Archivos.** Abre dos carpetas de prueba, recorre varias fotos con LT y RT, duplica y renombra una. Intenta deshacer el cambio con el nombre anterior ocupado. Después mueve un documento a la otra pestaña, comprueba los datos del destino y deshaz el traslado. En una copia grande comprueba que la cancelación deja el origen intacto.
8. **Ventanas.** Con dos aplicaciones normales, coloca una en cada mitad del monitor. Prueba las dos orientaciones. Las aplicaciones a pantalla completa, los juegos detectados y las ventanas de tamaño fijo deben quedar fuera de esta prueba.
9. **Escritorio.** Comprueba la salida normal y la de emergencia con Explorer activo. Aplica el [protocolo del laboratorio](LABORATORIO.md) antes, durante y después. Verifica también Inicio y el Explorador de archivos.

## Recuperación

El [supervisor](src/recovery.rs) registra Ctrl + Mayús + F11 antes de iniciar el ensayo. Exige que respondan tanto el panel como Inicio. Si el cierre solicitado no progresa, intenta minimizar sus ventanas. Para un escritorio alternativo, una [señal independiente](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createeventw) puede retirar el receptor propio aunque la interfaz se quede bloqueada. El [diagnóstico](src/rescue.rs) comprueba la identidad y la respuesta del escritorio y la barra. Si ambos faltan, el modo de rescate puede solicitar un único inicio de Explorer. En un escritorio alternativo, el supervisor espera a que termine un vuelo con Cometa antes de devolver Explorer. El programa no configura el shell de la cuenta.

**Abrir al iniciar sesión.** [startup.rs](src/startup.rs) guarda `Legion Panel.lnk` en la carpeta Inicio del usuario. Identifica los accesos propios por la [descripción](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ishelllinkw-setdescription), el destino local `Escritorio.exe` y la ausencia de argumentos. Un acceso sin esa descripción queda intacto aunque su destino se llame igual. «Otra copia» permite cambiar un acceso propio de versión. El panel vuelve a comprobar el estado antes de escribir.

Windows puede desactivarlo desde Aplicaciones de inicio. El panel [consulta el registro](https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-reggetvaluew) sin modificarlo. Si la lectura falla, muestra un guion y permite repetirla. Queda por contrastar la interpretación de `StartupApproved` en la versión de Windows de la consola.

**Apagar lo hace Windows.** «Apagar o reiniciar…» llama a [`ShutdownWindows`](https://learn.microsoft.com/en-us/windows/win32/shell/shell-shutdownwindows), que abre el diálogo de Explorer. [package.py](scripts/package.py) sigue rechazando cualquier ejecutable que importe las funciones para cerrar la sesión o apagar.

Esta comprobación es de solo lectura y devuelve un código de salida.

```powershell
(Start-Process .\Escritorio.exe -ArgumentList "--comprobar" -Wait -PassThru).ExitCode
```

| Código | Significado |
|---|---|
| 0 | Explorer responde en el escritorio y en la barra |
| 10 | Sesión o escritorio no disponibles para la comprobación |
| 11 | Exclusión preventiva |
| 12 | Faltan tanto el escritorio como la barra |
| 13 | Identidad, estado parcial o respuesta sin verificar |
| 14 / 15 | El supervisor no pudo iniciar el ensayo o confirmar el cierre del panel |
| 64 | Argumentos no reconocidos |

Si el escritorio no responde, intenta primero **Ctrl + Mayús + F11**. Como vía independiente, abre el Administrador de tareas con **Ctrl + Alt + Supr** y usa «Ejecutar nueva tarea» para abrir `explorer.exe` sin elevar permisos. Si Explorer se está recuperando, espera a que vuelva la barra.

**La sustitución del escritorio de la cuenta sigue fuera de la versión publicada.** Antes de plantearla faltan pruebas en un entorno Windows separado con una cuenta de rescate independiente. Deben cubrir ausencia del ejecutable, caída, bloqueo, pérdida del supervisor, salida de emergencia y reversión del inicio de sesión tras reiniciar. Un código 0 por sí solo no demuestra que Inicio y Archivos funcionen. La [prueba de bandeja](BANDEJA.md) no cubre ese recorrido. El [protocolo del laboratorio](LABORATORIO.md) separa las pruebas con Explorer de las de inicio alternativo y reversión.

## Referencias y avisos

Se estudiaron el filtrado y la navegación de [Glint](https://github.com/shadijhade/glint), el retorno al escritorio y la bandeja de [WinRust](https://github.com/HuhDept/WinRust), la personalización de [Smooth](https://github.com/fursonek/smooth), la barra de [Muelle](https://github.com/crafter-station/Muelle) y el muestreo de [Argus](https://github.com/Ray-lea/Argus). El panel implementa estos comportamientos en su propio motor sin incorporar código ni recursos de esos proyectos.

El [vídeo de Solis](https://x.com/solisapp1/status/2136934203098812480) y su [repositorio](https://github.com/canraenn9/solis) inspiraron la selección de módulos, la búsqueda desde la barra y el acceso al volumen por aplicación. [Smooth](https://github.com/fursonek/smooth) fue una referencia para las transiciones y la convivencia con Explorer. El diseño y la implementación del panel son independientes.

Las fuentes e iconos incluidos tienen sus propios avisos de [Inter](assets/LICENSE-Inter-OFL.txt), [Lucide](assets/LICENSE-Lucide-ISC.txt) y [Phosphor](assets/LICENSE-Phosphor-MIT.txt). Los ZIP incluyen además los avisos de Cargo, la biblioteca estándar de Rust y LLVM-MinGW. La [documentación anterior a 0.13.0](https://github.com/josete734/legion-panel/blob/594fc72d1c2d27e1a98e5a4c1c1c2feb5814ba15/README.md) conserva el historial de investigación y pruebas de las versiones previas.
