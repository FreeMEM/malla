# meshtastic 0.1.9 con un arreglo de Malla

Copia del crate [meshtastic](https://crates.io/crates/meshtastic) 0.1.9 (GPL-3.0).
Malla lo usa en lugar del publicado con `[patch.crates-io]` en `Cargo.toml`.

Tres cambios, todos en la parte Bluetooth.

1. En `scan_peripherals`: tras buscar nodos por Bluetooth se para la búsqueda con
   `adapter.stop_scan()`.
2. En `available_peripherals` (solo Linux): un nodo vale si BlueZ ya conoce su UUID
   de Meshtastic, anunciado o guardado al emparejar. Antes solo se miraba
   `discover_services()`, que sin conexión devuelve la lista vacía. Así el nodo se
   descartaba aunque estuviera encendido y cerca, y salía "no encuentro el nodo".
3. En `utils_internal.rs` (`build_ble_stream`): cada aviso del nodo se atiende leyendo
   hasta vaciar la cola. Antes se leía tantas veces como la diferencia entre el
   contador FromNum del nodo y una cuenta local. Ese contador no es el número de
   paquetes pendientes. Con la cuenta desfasada salían miles de lecturas vacías, y
   mientras duraban no se enviaba nada: los mensajes se quedaban en "Enviando".

Sin el primero, la búsqueda se queda abierta. BlueZ rechaza la siguiente y el segundo
intento de conexión del mismo proceso falla con "Failed to find …". En Malla eso
impedía reconectar cuando el nodo se reiniciaba.

Se puede quitar esta copia cuando una versión publicada incluya el arreglo.
