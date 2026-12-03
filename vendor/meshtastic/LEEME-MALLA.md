# meshtastic 0.1.9 con un arreglo de Malla

Copia del crate [meshtastic](https://crates.io/crates/meshtastic) 0.1.9 (GPL-3.0).
Malla lo usa en lugar del publicado con `[patch.crates-io]` en `Cargo.toml`.

Dos cambios, los dos en `src/connections/ble_handler.rs`.

1. En `scan_peripherals`: tras buscar nodos por Bluetooth se para la búsqueda con
   `adapter.stop_scan()`.
2. En `available_peripherals` (solo Linux): un nodo vale si BlueZ ya conoce su UUID
   de Meshtastic, anunciado o guardado al emparejar. Antes solo se miraba
   `discover_services()`, que sin conexión devuelve la lista vacía. Así el nodo se
   descartaba aunque estuviera encendido y cerca, y salía "no encuentro el nodo".

Sin el primero, la búsqueda se queda abierta. BlueZ rechaza la siguiente y el segundo
intento de conexión del mismo proceso falla con "Failed to find …". En Malla eso
impedía reconectar cuando el nodo se reiniciaba.

Se puede quitar esta copia cuando una versión publicada incluya el arreglo.
