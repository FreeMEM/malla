//! Pestaña Ajustes: tu nodo, canales, radio, módulos, administración y la app.

use base64::Engine;
use meshtastic::Message as _;

use super::config::{Kind, MODULES, RADIO};
use super::*;
use protobufs::admin_message::PayloadVariant as P;

const URL_PREFIX: &str = "https://meshtastic.org/e/#";

fn nav_row(title: &str, sub: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).subtitle(sub).activatable(true).use_markup(false).build();
    r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    r
}

fn page_with(title: &str, content: &impl IsA<gtk::Widget>, end: Option<&gtk::Button>) -> adw::NavigationPage {
    let header = adw::HeaderBar::new();
    if let Some(b) = end {
        header.pack_end(b);
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    adw::NavigationPage::builder().title(title).child(&tv).build()
}

/// Clave AES-256 al azar para un canal. Si el sistema no da azar, error: nunca una
/// clave a ceros o a medias.
fn random_key() -> Result<Vec<u8>, String> {
    let mut k = vec![0u8; 32];
    getrandom::fill(&mut k).map_err(|e| e.to_string())?;
    Ok(k)
}

fn psk_desc(psk: &[u8]) -> &'static str {
    match psk.len() {
        0 => "sin cifrado",
        1 => "clave por defecto (pública)",
        16 => "AES-128",
        32 => "AES-256",
        _ => "clave",
    }
}

/// Código QR como textura.
fn qr_texture(text: &str) -> Option<gdk::MemoryTexture> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let n = code.width();
    let colors = code.to_colors();
    let (scale, border) = (6usize, 4usize);
    let size = (n + border * 2) * scale;
    let mut px = vec![255u8; size * size * 4];
    for y in 0..n {
        for x in 0..n {
            if colors[y * n + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (xx, yy) = ((x + border) * scale + dx, (y + border) * scale + dy);
                        let i = (yy * size + xx) * 4;
                        px[i..i + 3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
    }
    Some(gdk::MemoryTexture::new(size as i32, size as i32, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(px), size * 4))
}

impl App {
    pub(super) fn open_settings_section(self: &Rc<Self>, key: &str) {
        self.w.stack.set_visible_child_name("ajustes");
        self.w.settings_nav.pop_to_tag("raiz");
        let page = match key {
            "usuario" => self.user_page(),
            "canales" => self.channels_page(),
            "posicion_fija" => self.fixed_position_page(),
            "info" => self.info_page(),
            "app" => self.app_page(),
            "respuestas" => self.auto_page(),
            k => {
                if let Some((_, t, _)) = RADIO.iter().find(|r| r.0 == k) {
                    self.config_page(Kind::Radio, k, t)
                } else if let Some((_, t, _)) = MODULES.iter().find(|r| r.0 == k) {
                    self.config_page(Kind::Module, k, t)
                } else {
                    return;
                }
            }
        };
        self.w.settings_nav.push(&page);
    }

    pub(super) fn rebuild_settings(self: &Rc<Self>) {
        let root = &self.w.settings_root;
        while let Some(c) = root.first_child() {
            root.remove(&c);
        }
        let page = adw::PreferencesPage::new();
        page.set_vexpand(true);
        let st = self.st.borrow();

        let g = adw::PreferencesGroup::builder().title("Tu nodo").build();
        let conn = adw::ActionRow::builder()
            .title(if st.connected { "Conectado" } else if st.connecting { "Conectando…" } else { "Desconectado" })
            .subtitle(st.target.as_ref().map(|t| t.label()).unwrap_or_else(|| "Pulsa Conectar arriba a la izquierda".into()))
            .use_markup(false)
            .build();
        let b = gtk::Button::builder().label(if st.connected { "Desconectar" } else { "Conectar…" }).valign(gtk::Align::Center).build();
        if st.connected {
            b.add_css_class("destructive-action");
        }
        let a = self.clone();
        let connected = st.connected;
        b.connect_clicked(move |_| if connected { a.send_cmd(Command::Disconnect) } else { a.open_connect_dialog() });
        conn.add_suffix(&b);
        g.add(&conn);

        let me = st.nodes.get(&st.my);
        let user_sub = me.map(|n| format!("{} ({})", n.display_name(), n.short_name)).unwrap_or_else(|| "Nombre largo y corto".into());
        let chans = st.channels_full.values().filter(|c| c.role != 0).count();
        let rows = [
            ("usuario", "Usuario", user_sub),
            ("canales", "Canales", format!("{chans} activos · compartir por QR o enlace")),
            ("posicion_fija", "Posición fija", "Fijar la posición sin GPS".to_string()),
            (
                "info",
                "Información del aparato",
                st.metadata.as_ref().map(|m| format!("Firmware {}", m.firmware_version)).unwrap_or_else(|| "Firmware y capacidades".into()),
            ),
        ];
        for (k, t, s) in rows {
            let r = nav_row(t, &s);
            let a = self.clone();
            r.connect_activated(move |_| a.open_settings_section(k));
            g.add(&r);
        }
        page.add(&g);

        let g = adw::PreferencesGroup::builder().title("Radio").build();
        for (k, t, s) in RADIO {
            let r = nav_row(t, s);
            let a = self.clone();
            r.connect_activated(move |_| a.open_settings_section(k));
            g.add(&r);
        }
        page.add(&g);

        let g = adw::PreferencesGroup::builder().title("Módulos").build();
        for (k, t, s) in MODULES {
            if st.connected && !st.modules.is_empty() && !st.modules.contains_key(k) {
                continue; // el firmware no lo tiene
            }
            let on = st.modules.get(k).and_then(|m| serde_json::to_value(m).ok()).and_then(|v| {
                v.get("payload_variant")?.as_object()?.values().next()?.get("enabled")?.as_bool()
            });
            let sub = match on {
                Some(true) => format!("Activado · {s}"),
                Some(false) => format!("Desactivado · {s}"),
                None => s.to_string(),
            };
            let r = nav_row(t, &sub);
            let a = self.clone();
            r.connect_activated(move |_| a.open_settings_section(k));
            g.add(&r);
        }
        page.add(&g);

        let g = adw::PreferencesGroup::builder()
            .title("Copia de seguridad")
            .description("La configuración del nodo en un fichero JSON, para guardarla o pasar sus ajustes a otro nodo.")
            .build();
        let rows: [(&str, &str, u8); 3] = [
            (
                "Guardar una copia completa…",
                "Todo, sin cifrar: claves de los canales, clave WiFi, contraseña de MQTT y la clave privada del nodo",
                0,
            ),
            ("Guardar una plantilla…", "Sin tu nombre, sin claves y sin canales, para compartirla", 1),
            ("Cargar desde un fichero…", "Aplica al nodo la configuración de una copia", 2),
        ];
        for (t, sub, k) in rows {
            let r = nav_row(t, sub);
            let a = self.clone();
            r.connect_activated(move |_| match k {
                0 => {
                    let a2 = a.clone();
                    a.confirm(
                        "¿Guardar una copia completa?",
                        "El fichero no va cifrado y lleva la clave privada de tu nodo y las claves de tus canales. \
                         Cualquiera que lo tenga puede leer tus canales y hacerse pasar por tu nodo. Guárdalo en un \
                         sitio seguro y no lo compartas; para compartir, usa la plantilla.",
                        "Guardar copia",
                        move || a2.export_config(false),
                    )
                }
                1 => a.export_config(true),
                _ => a.import_config(),
            });
            g.add(&r);
        }
        page.add(&g);

        let g = adw::PreferencesGroup::builder()
            .title("Administración")
            .description("Acciones sobre el nodo conectado. Las que cambian algo piden confirmación.")
            .build();
        let r = adw::ActionRow::builder().title("Poner en hora el nodo").subtitle("Le pasa la hora de este ordenador. Útil si no tiene GPS").activatable(true).build();
        let a = self.clone();
        r.connect_activated(move |_| {
            a.admin(vec![P::SetTimeOnly(now())]);
            a.toast("Hora enviada al nodo");
        });
        g.add(&r);
        let can_shutdown = st.metadata.as_ref().map(|m| m.can_shutdown).unwrap_or(true);
        let actions: Vec<(&str, &str, &str, P)> = vec![
            ("Reiniciar el nodo", "Se reinicia en 5 segundos y Malla vuelve a conectar sola.", "Reiniciar", P::RebootSeconds(5)),
            ("Apagar el nodo", "Se apaga en 5 segundos. Para encenderlo hay que pulsar su botón o desenchufarlo.", "Apagar", P::ShutdownSeconds(5)),
            ("Borrar la lista de nodos", "El nodo olvida todos los nodos conocidos. Se irán llenando de nuevo.", "Borrar", P::NodedbReset(true)),
            ("Restablecer la configuración", "Vuelve a los valores de fábrica la configuración, pero guarda las claves.", "Restablecer", P::FactoryResetConfig(1)),
            ("Restablecer de fábrica", "Borra todo, incluidas las claves de cifrado del nodo. No se puede deshacer.", "Borrar todo", P::FactoryResetDevice(1)),
        ];
        for (t, body, verb, payload) in actions {
            if t.starts_with("Apagar") && !can_shutdown {
                continue;
            }
            let r = adw::ActionRow::builder().title(t).activatable(true).build();
            if verb != "Reiniciar" {
                r.add_css_class("error");
            }
            let a = self.clone();
            let payload = Rc::new(payload);
            r.connect_activated(move |_| {
                let a2 = a.clone();
                let p = payload.clone();
                a.confirm(&format!("¿{t}?"), body, verb, move || {
                    a2.admin(vec![(*p).clone()]);
                });
            });
            g.add(&r);
        }
        page.add(&g);

        let g = adw::PreferencesGroup::builder().title("Aplicación").build();
        let r = nav_row("Preferencias de Malla", "Avisos, arranque, tema, respuestas rápidas y datos");
        let a = self.clone();
        r.connect_activated(move |_| a.open_settings_section("app"));
        g.add(&r);
        let r = nav_row(
            "Respuestas automáticas",
            if st.saved.prefs.auto_on { "Activadas · contesta solo a ciertas palabras" } else { "Desactivadas · contestar solo a ciertas palabras" },
        );
        let a = self.clone();
        r.connect_activated(move |_| a.open_settings_section("respuestas"));
        g.add(&r);
        page.add(&g);

        drop(st);
        root.append(&page);
    }

    fn user_page(self: &Rc<Self>) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let user = self.st.borrow().my_user.clone();
        let save = gtk::Button::builder().label("Guardar").sensitive(user.is_some()).build();
        save.add_css_class("suggested-action");
        let g = adw::PreferencesGroup::builder()
            .description("Así te ven los demás. El nombre corto sale en los mapas y en las pantallas pequeñas.")
            .build();
        let long = adw::EntryRow::builder().title("Nombre largo (hasta 39 letras)").build();
        let short = adw::EntryRow::builder().title("Nombre corto (hasta 4 letras)").build();
        let lic = adw::SwitchRow::builder()
            .title("Radioaficionado con licencia")
            .subtitle("Usa tu indicativo como nombre. Desactiva el cifrado, como exige la ley.")
            .build();
        if let Some(u) = &user {
            long.set_text(&u.long_name);
            short.set_text(&u.short_name);
            lic.set_active(u.is_licensed);
        }
        g.add(&long);
        g.add(&short);
        g.add(&lic);
        page.add(&g);
        let a = self.clone();
        save.connect_clicked(move |_| {
            let Some(mut u) = a.st.borrow().my_user.clone() else { return };
            let l: String = long.text().trim().chars().take(39).collect();
            let s: String = short.text().trim().chars().take(4).collect();
            if l.is_empty() || s.is_empty() {
                a.toast("Los dos nombres son obligatorios");
                return;
            }
            u.long_name = l;
            u.short_name = s;
            u.is_licensed = lic.is_active();
            if a.admin(vec![P::SetOwner(u.clone())]) {
                a.st.borrow_mut().my_user = Some(u);
            }
        });
        page_with("Usuario", &page, Some(&save))
    }

    fn channel_url(&self) -> Option<String> {
        let st = self.st.borrow();
        let settings: Vec<protobufs::ChannelSettings> =
            st.channels_full.values().filter(|c| c.role != 0).filter_map(|c| c.settings.clone()).collect();
        if settings.is_empty() {
            return None;
        }
        let lora = st.config.get("lora").and_then(|c| match &c.payload_variant {
            Some(protobufs::config::PayloadVariant::Lora(l)) => Some(l.clone()),
            _ => None,
        });
        let set = protobufs::ChannelSet { settings, lora_config: lora };
        Some(format!("{URL_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(set.encode_to_vec())))
    }

    fn channels_page(self: &Rc<Self>) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let st = self.st.borrow();
        let g = adw::PreferencesGroup::builder()
            .title("Canales del nodo")
            .description("El primario lleva la posición y la telemetría. Hasta 7 secundarios para grupos privados.")
            .build();
        let mut free = None;
        for i in 0..8u32 {
            match st.channels_full.get(&i) {
                Some(c) if c.role != 0 => {
                    let s = c.settings.clone().unwrap_or_default();
                    let name = if s.name.is_empty() { st.channel_name(i) } else { s.name.clone() };
                    let mut sub = vec![if c.role == 1 { "primario".to_string() } else { "secundario".to_string() }, psk_desc(&s.psk).to_string()];
                    if s.uplink_enabled {
                        sub.push("sube a MQTT".into());
                    }
                    if s.downlink_enabled {
                        sub.push("baja de MQTT".into());
                    }
                    let r = nav_row(&format!("{i} · {name}"), &sub.join(" · "));
                    let a = self.clone();
                    r.connect_activated(move |_| {
                        let p = a.channel_edit_page(i);
                        a.w.settings_nav.push(&p);
                    });
                    g.add(&r);
                }
                _ => {
                    if free.is_none() && i > 0 {
                        free = Some(i);
                    }
                }
            }
        }
        if st.channels_full.is_empty() {
            g.add(&adw::ActionRow::builder().title("Conéctate al nodo para ver sus canales").build());
        }
        if let Some(i) = free.filter(|_| st.connected) {
            let add = gtk::Button::builder().label("Añadir canal").valign(gtk::Align::Center).build();
            let a = self.clone();
            add.connect_clicked(move |_| {
                let p = a.channel_edit_page(i);
                a.w.settings_nav.push(&p);
            });
            g.set_header_suffix(Some(&add));
        }
        page.add(&g);
        drop(st);

        // Compartir.
        if let Some(url) = self.channel_url() {
            let g = adw::PreferencesGroup::builder()
                .title("Compartir")
                .description("Escanéalo con la app del móvil para unirte a estos canales. Cualquiera con el código puede leerlos.")
                .build();
            if let Some(t) = qr_texture(&url) {
                let pic = gtk::Picture::for_paintable(&t);
                pic.set_size_request(260, 260);
                pic.set_can_shrink(true);
                pic.set_halign(gtk::Align::Center);
                pic.set_margin_bottom(12);
                g.add(&pic);
            }
            let r = adw::ActionRow::builder().title("Enlace").subtitle(&url).subtitle_lines(3).use_markup(false).build();
            r.add_css_class("property");
            let copy = gtk::Button::builder().icon_name("edit-copy-symbolic").tooltip_text("Copiar").valign(gtk::Align::Center).build();
            copy.add_css_class("flat");
            let a = self.clone();
            let u = url.clone();
            copy.connect_clicked(move |b| {
                b.clipboard().set_text(&u);
                a.toast("Enlace copiado");
            });
            r.add_suffix(&copy);
            g.add(&r);
            page.add(&g);
        }

        // Importar.
        let g = adw::PreferencesGroup::builder()
            .title("Importar")
            .description("Pega un enlace meshtastic.org/e/#… para sustituir los canales del nodo.")
            .build();
        let entry = adw::EntryRow::builder().title("Enlace de canales").build();
        let go = gtk::Button::builder().label("Importar…").valign(gtk::Align::Center).build();
        entry.add_suffix(&go);
        g.add(&entry);
        page.add(&g);
        let a = self.clone();
        go.connect_clicked(move |_| a.import_channels(entry.text().trim()));

        page_with("Canales", &page, None)
    }

    fn import_channels(self: &Rc<Self>, url: &str) {
        let b64 = url.split('#').nth(1).unwrap_or(url).split('?').next().unwrap_or("");
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(b64.trim_end_matches('='))
            .or_else(|_| base64::engine::general_purpose::STANDARD.decode(b64));
        let Ok(bytes) = bytes else {
            self.toast("El enlace no es válido");
            return;
        };
        let Ok(set) = protobufs::ChannelSet::decode(bytes.as_slice()) else {
            self.toast("El enlace no contiene canales de Meshtastic");
            return;
        };
        if set.settings.is_empty() {
            self.toast("El enlace no trae ningún canal");
            return;
        }
        let names: Vec<String> = set
            .settings
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{i}: {}", if s.name.is_empty() { "(por defecto)" } else { &s.name }))
            .collect();
        let body = format!(
            "Se sustituyen los canales del nodo por:\n{}\n{}",
            names.join("\n"),
            if set.lora_config.is_some() { "\nTambién se aplica la configuración LoRa del enlace y el nodo se reiniciará." } else { "" }
        );
        let a = self.clone();
        self.confirm("¿Importar canales?", &body, "Importar", move || {
            let mut list = vec![];
            for i in 0..8usize {
                let ch = match set.settings.get(i) {
                    Some(s) => protobufs::Channel { index: i as i32, settings: Some(s.clone()), role: if i == 0 { 1 } else { 2 } },
                    None => protobufs::Channel { index: i as i32, settings: None, role: 0 },
                };
                list.push(P::SetChannel(ch));
            }
            if let Some(l) = set.lora_config.clone() {
                list.push(P::SetConfig(protobufs::Config { payload_variant: Some(protobufs::config::PayloadVariant::Lora(l)) }));
            }
            a.admin(list);
        });
    }

    fn channel_edit_page(self: &Rc<Self>, index: u32) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let existing = self.st.borrow().channels_full.get(&index).cloned().filter(|c| c.role != 0);
        let s = existing.as_ref().and_then(|c| c.settings.clone()).unwrap_or_default();
        let role = existing.as_ref().map(|c| c.role).unwrap_or(2);

        let g = adw::PreferencesGroup::builder()
            .description(if role == 1 {
                "Canal primario. Sin nombre usa el del preajuste LoRa (LongFast…). Cambiarlo te separa de la red pública."
            } else {
                "Canal secundario. Quien quiera hablar en él necesita el mismo nombre y la misma clave."
            })
            .build();
        let name = adw::EntryRow::builder().title("Nombre (hasta 11 letras)").text(&s.name).build();
        let key_model = gtk::StringList::new(&["Por defecto (pública)", "Aleatoria AES-256", "Sin cifrado", "Personalizada (base64)"]);
        let key = adw::ComboRow::builder().title("Clave").model(&key_model).build();
        let custom = adw::EntryRow::builder().title("Clave en base64").build();
        let cur_b64 = base64::engine::general_purpose::STANDARD.encode(&s.psk);
        custom.set_text(&cur_b64);
        key.set_selected(match s.psk.len() {
            1 if s.psk[0] == 1 => 0,
            0 => 2,
            _ => 3,
        });
        if existing.is_none() {
            key.set_selected(1);
        }
        let set_vis = {
            let custom = custom.clone();
            move |k: &adw::ComboRow| custom.set_visible(k.selected() == 3)
        };
        set_vis(&key);
        key.connect_selected_notify(set_vis);
        let up = adw::SwitchRow::builder().title("Subir a MQTT").active(s.uplink_enabled).build();
        let down = adw::SwitchRow::builder().title("Bajar de MQTT").active(s.downlink_enabled).build();
        let ms = s.module_settings.clone().unwrap_or_default();
        let prec = adw::SpinRow::builder()
            .title("Precisión de la posición")
            .subtitle("0 = no compartir; 32 = exacta; 13 ≈ 3 km")
            .adjustment(&gtk::Adjustment::new(ms.position_precision as f64, 0.0, 32.0, 1.0, 1.0, 0.0))
            .build();
        let muted = adw::SwitchRow::builder().title("Silenciado en el aparato").active(ms.is_muted).build();
        for w in [name.upcast_ref::<gtk::Widget>(), key.upcast_ref(), custom.upcast_ref(), up.upcast_ref(), down.upcast_ref(), prec.upcast_ref(), muted.upcast_ref()] {
            g.add(w);
        }
        page.add(&g);

        if role == 2 && existing.is_some() {
            let g = adw::PreferencesGroup::new();
            let del = gtk::Button::builder().label("Borrar este canal").halign(gtk::Align::Center).build();
            del.add_css_class("destructive-action");
            del.add_css_class("pill");
            let a = self.clone();
            del.connect_clicked(move |_| {
                let a2 = a.clone();
                a.confirm("¿Borrar el canal?", "Dejarás de recibir sus mensajes.", "Borrar", move || {
                    if !a2.admin(vec![P::SetChannel(protobufs::Channel { index: index as i32, settings: None, role: 0 })]) {
                        return;
                    }
                    a2.st.borrow_mut().channels_full.remove(&index);
                    a2.st.borrow_mut().channels.remove(&index);
                    a2.w.settings_nav.pop();
                    a2.rebuild_convs();
                });
            });
            g.add(&del);
            page.add(&g);
        }

        let save = gtk::Button::builder().label("Guardar").build();
        save.add_css_class("suggested-action");
        let a = self.clone();
        save.connect_clicked(move |_| {
            let mut s = s.clone();
            s.name = name.text().trim().chars().take(11).collect();
            s.psk = match key.selected() {
                0 => vec![1],
                1 => match random_key() {
                    Ok(k) => k,
                    Err(e) => {
                        a.toast(&format!("No se pudo generar una clave aleatoria: {e}"));
                        return;
                    }
                },
                2 => vec![],
                _ => match base64::engine::general_purpose::STANDARD.decode(custom.text().trim()) {
                    Ok(k) if [0, 1, 16, 32].contains(&k.len()) => k,
                    _ => {
                        a.toast("La clave debe ser base64 de 16 o 32 bytes");
                        return;
                    }
                },
            };
            if role == 2 && s.name.is_empty() {
                a.toast("Los canales secundarios necesitan nombre");
                return;
            }
            s.uplink_enabled = up.is_active();
            s.downlink_enabled = down.is_active();
            s.module_settings = Some(protobufs::ModuleSettings { position_precision: prec.value() as u32, is_muted: muted.is_active() });
            let ch = protobufs::Channel { index: index as i32, settings: Some(s.clone()), role };
            if !a.admin(vec![P::SetChannel(ch.clone())]) {
                return;
            }
            a.st.borrow_mut().channels_full.insert(index, ch);
            a.st.borrow_mut().channels.insert(index, ChannelInfo { index, name: s.name.clone(), role });
            a.rebuild_convs();
            a.w.settings_nav.pop();
        });
        page_with(if existing.is_some() { "Editar canal" } else { "Nuevo canal" }, &page, Some(&save))
    }

    fn fixed_position_page(self: &Rc<Self>) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let (la, lo, alt) = {
            let st = self.st.borrow();
            let n = st.nodes.get(&st.my);
            (n.and_then(|n| n.lat).unwrap_or(0.0), n.and_then(|n| n.lon).unwrap_or(0.0), n.and_then(|n| n.alt).unwrap_or(0))
        };
        let g = adw::PreferencesGroup::builder()
            .description("Para nodos sin GPS o fijos en un tejado. También puedes hacer clic derecho en el mapa.")
            .build();
        let lat = adw::SpinRow::builder().title("Latitud").digits(6).adjustment(&gtk::Adjustment::new(la, -90.0, 90.0, 0.0001, 0.01, 0.0)).build();
        let lon = adw::SpinRow::builder().title("Longitud").digits(6).adjustment(&gtk::Adjustment::new(lo, -180.0, 180.0, 0.0001, 0.01, 0.0)).build();
        let al = adw::SpinRow::builder().title("Altitud (m)").adjustment(&gtk::Adjustment::new(alt as f64, -500.0, 9000.0, 1.0, 10.0, 0.0)).build();
        g.add(&lat);
        g.add(&lon);
        g.add(&al);
        page.add(&g);
        let g = adw::PreferencesGroup::new();
        let remove = gtk::Button::builder().label("Quitar la posición fija").halign(gtk::Align::Center).build();
        remove.add_css_class("pill");
        let a = self.clone();
        remove.connect_clicked(move |_| {
            a.admin(vec![P::RemoveFixedPosition(true)]);
        });
        g.add(&remove);
        page.add(&g);
        let save = gtk::Button::builder().label("Fijar").build();
        save.add_css_class("suggested-action");
        let a = self.clone();
        save.connect_clicked(move |_| a.set_fixed_position(lat.value(), lon.value(), al.value() as i32));
        page_with("Posición fija", &page, Some(&save))
    }

    fn info_page(self: &Rc<Self>) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let st = self.st.borrow();
        let g = adw::PreferencesGroup::new();
        let row = |t: &str, v: String| {
            let r = adw::ActionRow::builder().title(t).subtitle(v).use_markup(false).build();
            r.add_css_class("property");
            g.add(&r);
        };
        row("Identificador", Node::id_str(st.my));
        row("Conexión", st.target.as_ref().map(|t| t.label()).unwrap_or_else(|| "ninguna".into()));
        row("Nodos conocidos", st.nodes.len().to_string());
        if let Some(m) = &st.metadata {
            row("Firmware", m.firmware_version.clone());
            row("Modelo", hw_name(m.hw_model));
            row("Función", role_name(m.role));
            let yes = |b: bool| if b { "sí" } else { "no" };
            row("WiFi", yes(m.has_wifi).into());
            row("Bluetooth", yes(m.has_bluetooth).into());
            row("Ethernet", yes(m.has_ethernet).into());
            row("Cifrado de clave pública", yes(m.has_pkc).into());
            row("Puede apagarse", yes(m.can_shutdown).into());
            row("Versión del estado", m.device_state_version.to_string());
        } else {
            row("Firmware", "conéctate para leerlo".into());
        }
        page.add(&g);
        drop(st);
        page_with("Información del aparato", &page, None)
    }

    fn app_page(self: &Rc<Self>) -> adw::NavigationPage {
        let page = adw::PreferencesPage::new();
        let prefs = self.st.borrow().saved.prefs.clone();

        let g = adw::PreferencesGroup::builder().title("Avisos").build();
        let notify = adw::SwitchRow::builder().title("Avisar al llegar mensajes").active(prefs.notify).build();
        let notify_ch = adw::SwitchRow::builder()
            .title("Avisar también de los canales")
            .subtitle("Si lo apagas, solo avisan los mensajes directos")
            .active(prefs.notify_channels)
            .build();
        g.add(&notify);
        g.add(&notify_ch);
        page.add(&g);

        let g = adw::PreferencesGroup::builder().title("Arranque y aspecto").build();
        let auto = adw::SwitchRow::builder().title("Abrir Malla al iniciar la sesión").active(store::autostart_path().exists()).build();
        let hidden = adw::SwitchRow::builder()
            .title("Arrancar escondida en la bandeja")
            .active(prefs.start_hidden)
            .build();
        let theme_model = gtk::StringList::new(&["Como el sistema", "Claro", "Oscuro"]);
        let theme = adw::ComboRow::builder().title("Tema").model(&theme_model).build();
        theme.set_selected(match prefs.theme.as_str() {
            "claro" => 1,
            "oscuro" => 2,
            _ => 0,
        });
        let updates = adw::SwitchRow::builder()
            .title("Avisar de versiones nuevas")
            .subtitle("Al arrancar, pregunta a GitHub cuál es la última versión")
            .active(prefs.check_updates)
            .build();
        g.add(&auto);
        g.add(&hidden);
        g.add(&theme);
        g.add(&updates);
        page.add(&g);
        let a = self.clone();
        updates.connect_active_notify(move |r| {
            a.st.borrow_mut().saved.prefs.check_updates = r.is_active();
            a.save();
        });

        let a = self.clone();
        notify.connect_active_notify(move |r| {
            a.st.borrow_mut().saved.prefs.notify = r.is_active();
            a.save();
        });
        let a = self.clone();
        notify_ch.connect_active_notify(move |r| {
            a.st.borrow_mut().saved.prefs.notify_channels = r.is_active();
            a.save();
        });
        let a = self.clone();
        auto.connect_active_notify(move |r| {
            if let Err(e) = store::set_autostart(r.is_active()) {
                a.toast(&format!("No se pudo cambiar el arranque: {e}"));
            }
        });
        let a = self.clone();
        hidden.connect_active_notify(move |r| {
            a.st.borrow_mut().saved.prefs.start_hidden = r.is_active();
            a.save();
        });
        let a = self.clone();
        theme.connect_selected_notify(move |r| {
            let t = ["", "claro", "oscuro"][r.selected() as usize % 3].to_string();
            apply_theme(&t);
            a.st.borrow_mut().saved.prefs.theme = t;
            a.save();
        });

        // Respuestas rápidas.
        let g = adw::PreferencesGroup::builder()
            .title("Respuestas rápidas")
            .description("Salen encima del cuadro de texto. Un clic las escribe.")
            .build();
        let rows: Rc<RefCell<Vec<adw::EntryRow>>> = Rc::new(RefCell::new(vec![]));
        let add_row = {
            let g = g.downgrade();
            let rows = Rc::downgrade(&rows);
            move |text: &str| {
                let (Some(g), Some(rows)) = (g.upgrade(), rows.upgrade()) else { return };
                let r = adw::EntryRow::builder().title("Frase").text(text).build();
                let del = gtk::Button::builder().icon_name("user-trash-symbolic").valign(gtk::Align::Center).build();
                del.add_css_class("flat");
                let gg = g.downgrade();
                let rr = r.downgrade();
                let rows2 = Rc::downgrade(&rows);
                del.connect_clicked(move |_| {
                    if let (Some(gg), Some(rr), Some(rows2)) = (gg.upgrade(), rr.upgrade(), rows2.upgrade()) {
                        gg.remove(&rr);
                        rows2.borrow_mut().retain(|x| x != &rr);
                    }
                });
                r.add_suffix(&del);
                g.add(&r);
                rows.borrow_mut().push(r);
            }
        };
        for q in &prefs.quick {
            add_row(q);
        }
        let bx = gtk::Box::builder().spacing(6).build();
        let addb = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Añadir").build();
        addb.add_css_class("flat");
        let saveq = gtk::Button::with_label("Guardar");
        bx.append(&addb);
        bx.append(&saveq);
        g.set_header_suffix(Some(&bx));
        let add2 = add_row.clone();
        addb.connect_clicked(move |_| add2(""));
        let a = self.clone();
        let rows2 = rows.clone();
        saveq.connect_clicked(move |_| {
            let v: Vec<String> = rows2.borrow().iter().map(|r| r.text().trim().to_string()).filter(|s| !s.is_empty()).collect();
            a.st.borrow_mut().saved.prefs.quick = v;
            a.save();
            a.rebuild_quick();
            a.toast("Respuestas rápidas guardadas");
        });
        page.add(&g);

        // Datos.
        let g = adw::PreferencesGroup::builder()
            .title("Datos guardados")
            .description(format!("En {}", glib::user_data_dir().join("malla").display()))
            .build();
        let (nm, nt, nw) = {
            let st = self.st.borrow();
            (st.saved.messages.len(), st.saved.telemetry.values().map(|v| v.len()).sum::<usize>(), st.saved.waypoints.len())
        };
        let clear_msgs = adw::ActionRow::builder().title("Borrar el historial de mensajes").subtitle(format!("{nm} mensajes")).activatable(true).build();
        let clear_tel = adw::ActionRow::builder()
            .title("Borrar telemetría, rastros y traceroutes")
            .subtitle(format!("{nt} medidas"))
            .activatable(true)
            .build();
        let clear_wp = adw::ActionRow::builder().title("Borrar los puntos del mapa").subtitle(format!("{nw} puntos")).activatable(true).build();
        for r in [&clear_msgs, &clear_tel, &clear_wp] {
            r.add_css_class("error");
            g.add(r);
        }
        let a = self.clone();
        clear_msgs.connect_activated(move |_| {
            let a2 = a.clone();
            a.confirm("¿Borrar los mensajes?", "Se borra el historial de este equipo. La radio no guarda copia.", "Borrar", move || {
                a2.st.borrow_mut().saved.messages.clear();
                a2.save();
                a2.rebuild_convs();
                a2.rebuild_messages();
            });
        });
        let a = self.clone();
        clear_tel.connect_activated(move |_| {
            let a2 = a.clone();
            a.confirm("¿Borrar la telemetría?", "Se borran gráficas, rastros y traceroutes guardados en este equipo.", "Borrar", move || {
                let mut st = a2.st.borrow_mut();
                st.saved.telemetry.clear();
                st.saved.tracks.clear();
                st.saved.traces.clear();
                drop(st);
                a2.save();
            });
        });
        let a = self.clone();
        clear_wp.connect_activated(move |_| {
            let a2 = a.clone();
            a.confirm("¿Borrar los puntos?", "Solo se borran en este equipo; el resto de la malla los conserva.", "Borrar", move || {
                a2.st.borrow_mut().saved.waypoints.clear();
                a2.save();
                a2.rebuild_waypoints();
            });
        });
        page.add(&g);

        page_with("Preferencias de Malla", &page, None)
    }

    /// Copia de la configuración en JSON. Con `template`, sin datos personales ni claves.
    fn backup_json(&self, template: bool) -> Option<serde_json::Value> {
        let st = self.st.borrow();
        if st.config.is_empty() {
            return None;
        }
        let mut config = serde_json::Map::new();
        for (k, c) in &st.config {
            if template && k == "security" {
                continue;
            }
            let mut v = serde_json::to_value(c).ok()?;
            if template {
                template_config(&mut v);
            }
            config.insert(k.clone(), v);
        }
        let mut modules = serde_json::Map::new();
        for (k, c) in &st.modules {
            let mut v = serde_json::to_value(c).ok()?;
            if template {
                template_module(&mut v);
            }
            modules.insert(k.clone(), v);
        }
        let mut out = serde_json::json!({
            "malla_copia": 1,
            "tipo": if template { "plantilla" } else { "completa" },
            "fecha": fmt_datetime(now()),
            "firmware": st.metadata.as_ref().map(|m| m.firmware_version.clone()).unwrap_or_default(),
            "config": config,
            "module_config": modules,
        });
        if !template {
            out["nodo"] = serde_json::Value::String(Node::id_str(st.my));
            if let Some(u) = &st.my_user {
                out["owner"] = serde_json::to_value(u).ok()?;
            }
            let ch: Vec<&protobufs::Channel> = st.channels_full.values().collect();
            out["channels"] = serde_json::to_value(ch).ok()?;
        }
        Some(out)
    }

    pub(super) fn export_config(self: &Rc<Self>, template: bool) {
        let Some(v) = self.backup_json(template) else {
            self.toast("Conéctate a tu nodo para leer su configuración");
            return;
        };
        let id = Node::id_str(self.st.borrow().my).trim_start_matches('!').to_string();
        let name = if template { "malla-plantilla.json".to_string() } else { format!("malla-copia-{id}.json") };
        let dialog = gtk::FileDialog::builder().title(if template { "Guardar plantilla" } else { "Guardar copia" }).initial_name(name).build();
        let a = self.clone();
        dialog.save(Some(&self.w.window), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let Some(path) = file.path() else { return };
            let text = serde_json::to_string_pretty(&v).unwrap_or_default();
            match write_private(&path, text.as_bytes()) {
                Ok(()) => a.toast(&format!("Configuración guardada en {}", path.display())),
                Err(e) => a.toast(&format!("No se pudo guardar: {e}")),
            }
        });
    }

    pub(super) fn import_config(self: &Rc<Self>) {
        if !self.st.borrow().connected {
            self.toast("Conéctate al nodo al que quieres pasar la configuración");
            return;
        }
        let dialog = gtk::FileDialog::builder().title("Cargar configuración").build();
        let a = self.clone();
        dialog.open(Some(&self.w.window), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let Some(path) = file.path() else { return };
            match parse_backup(&path) {
                Ok(copia) => {
                    let mio = Node::id_str(a.st.borrow().my);
                    let mismo = copia.nodo.as_deref() == Some(mio.as_str());
                    let (list, resumen) = copia.ordenes(mismo);
                    if list.is_empty() {
                        a.toast("La copia solo trae la identidad de otro nodo, y esa no se copia");
                        return;
                    }
                    let aviso = if copia.security.is_some() && !mismo {
                        " La identidad del nodo (sus claves) no se copia."
                    } else {
                        ""
                    };
                    let a2 = a.clone();
                    a.confirm(
                        "¿Cargar esta configuración?",
                        &format!("Se aplicará al nodo conectado: {resumen}.{aviso} El nodo se reiniciará."),
                        "Cargar",
                        move || {
                            a2.admin(list.clone());
                        },
                    );
                }
                Err(e) => a.toast(&format!("No se pudo leer la copia: {e}")),
            }
        });
    }
}

/// Escribe un fichero que solo puede leer la persona (0600), también si ya existía.
fn write_private(path: &std::path::Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(b)
}

/// Una copia de Malla leída: las órdenes que la aplican, con la sección de seguridad aparte.
struct Copia {
    /// Nodo del que salió la copia ("!1234abcd"), si lo dice.
    nodo: Option<String>,
    owner: Option<protobufs::User>,
    /// Secciones de radio, sin la de seguridad.
    config: Vec<protobufs::Config>,
    /// La sección de seguridad: lleva la clave privada del nodo.
    security: Option<protobufs::Config>,
    modules: Vec<protobufs::ModuleConfig>,
    channels: Vec<protobufs::Channel>,
}

impl Copia {
    /// Las órdenes que aplican la copia y su resumen. La seguridad solo va si la copia
    /// es del mismo nodo (`mismo`): en otro, los dos quedarían con la misma identidad.
    fn ordenes(&self, mismo: bool) -> (Vec<P>, String) {
        let mut list = vec![];
        let mut parts = vec![];
        if let Some(u) = &self.owner {
            list.push(P::SetOwner(u.clone()));
            parts.push("tu usuario".to_string());
        }
        let mut n = 0;
        for c in self.config.iter().chain(self.security.iter().filter(|_| mismo)) {
            list.push(P::SetConfig(c.clone()));
            n += 1;
        }
        if n > 0 {
            parts.push(format!("{n} secciones de radio"));
        }
        if !self.modules.is_empty() {
            list.extend(self.modules.iter().cloned().map(P::SetModuleConfig));
            parts.push(format!("{} módulos", self.modules.len()));
        }
        if !self.channels.is_empty() {
            list.extend(self.channels.iter().cloned().map(P::SetChannel));
            parts.push(format!("{} canales", self.channels.len()));
        }
        (list, parts.join(", "))
    }
}

/// Quita de una sección de radio lo que no debe ir en una plantilla: la clave de la WiFi, la
/// posición fija y el PIN fijo de Bluetooth. Un nodo con "PIN fijo" pasa a "PIN al azar" (lo de
/// fábrica): con el PIN vacío, quien cargue la plantilla se quedaría con el PIN 000000.
fn template_config(v: &mut serde_json::Value) {
    use serde_json::Value;
    if let Some(n) = v.pointer_mut("/payload_variant/network") {
        n["wifi_psk"] = Value::String(String::new());
    }
    if let Some(pos) = v.pointer_mut("/payload_variant/position") {
        pos["fixed_position"] = Value::Bool(false);
    }
    if let Some(b) = v.pointer_mut("/payload_variant/bluetooth") {
        b["fixed_pin"] = Value::from(0);
        if b["mode"] == Value::from(protobufs::config::bluetooth_config::PairingMode::FixedPin as i32) {
            b["mode"] = Value::from(protobufs::config::bluetooth_config::PairingMode::RandomPin as i32);
        }
    }
}

/// Quita de un módulo lo que no debe ir en una plantilla: el usuario y la contraseña de MQTT.
fn template_module(v: &mut serde_json::Value) {
    if let Some(m) = v.pointer_mut("/payload_variant/mqtt") {
        m["username"] = serde_json::Value::String(String::new());
        m["password"] = serde_json::Value::String(String::new());
    }
}

/// Lee una copia de Malla.
fn parse_backup(path: &std::path::Path) -> Result<Copia, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if v.get("malla_copia").is_none() {
        return Err("no es una copia de Malla".into());
    }
    let mut copia = Copia {
        nodo: v.get("nodo").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).map(str::to_string),
        owner: None,
        config: vec![],
        security: None,
        modules: vec![],
        channels: vec![],
    };
    if let Some(o) = v.get("owner").filter(|o| !o.is_null()) {
        copia.owner = Some(serde_json::from_value(o.clone()).map_err(|e| format!("usuario: {e}"))?);
    }
    for (k, c) in v.get("config").and_then(|c| c.as_object()).into_iter().flatten() {
        let c: protobufs::Config = serde_json::from_value(c.clone()).map_err(|e| format!("{k}: {e}"))?;
        if matches!(c.payload_variant, Some(protobufs::config::PayloadVariant::Security(_))) {
            copia.security = Some(c);
        } else {
            copia.config.push(c);
        }
    }
    for (k, c) in v.get("module_config").and_then(|c| c.as_object()).into_iter().flatten() {
        copia.modules.push(serde_json::from_value(c.clone()).map_err(|e| format!("{k}: {e}"))?);
    }
    for c in v.get("channels").and_then(|c| c.as_array()).into_iter().flatten() {
        copia.channels.push(serde_json::from_value(c.clone()).map_err(|e| format!("canal: {e}"))?);
    }
    if copia.ordenes(true).0.is_empty() {
        return Err("la copia está vacía".into());
    }
    Ok(copia)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protobufs::{config, module_config};

    #[test]
    fn copia_solo_legible_por_ti() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("malla-prueba-copia-{}.json", std::process::id()));
        std::fs::write(&p, b"viejo").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&p, b"{}").unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&p).unwrap(), b"{}");
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn clave_aleatoria_de_verdad() {
        let a = random_key().unwrap();
        let b = random_key().unwrap();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(a.iter().any(|&x| x != 0));
    }

    #[test]
    fn plantilla_sin_pin_de_bluetooth() {
        use config::bluetooth_config::PairingMode;
        let bt = |mode: PairingMode| protobufs::Config {
            payload_variant: Some(config::PayloadVariant::Bluetooth(config::BluetoothConfig { enabled: true, mode: mode as i32, fixed_pin: 482913 })),
        };
        for (antes, despues) in [(PairingMode::FixedPin, PairingMode::RandomPin), (PairingMode::NoPin, PairingMode::NoPin)] {
            let mut v = serde_json::to_value(bt(antes)).unwrap();
            template_config(&mut v);
            assert!(!v.to_string().contains("482913"), "{v}");
            // Se sigue leyendo como una sección de radio, con el modo que toca.
            let c: protobufs::Config = serde_json::from_value(v).unwrap();
            let Some(config::PayloadVariant::Bluetooth(b)) = c.payload_variant else { panic!() };
            assert_eq!((b.mode, b.fixed_pin, b.enabled), (despues as i32, 0, true));
        }
        let mqtt = serde_json::json!({"payload_variant": {"mqtt": {"username": "yo", "password": "secreta", "address": "mqtt.ejemplo"}}});
        let mut v = mqtt.clone();
        template_module(&mut v);
        assert_eq!((v["payload_variant"]["mqtt"]["username"].as_str(), v["payload_variant"]["mqtt"]["password"].as_str()), (Some(""), Some("")));
        assert_eq!(v["payload_variant"]["mqtt"]["address"], "mqtt.ejemplo");
    }

    #[test]
    fn copia_ida_y_vuelta() {
        let lora = protobufs::Config {
            payload_variant: Some(config::PayloadVariant::Lora(config::LoRaConfig { hop_limit: 5, tx_enabled: true, ..Default::default() })),
        };
        let mqtt = protobufs::ModuleConfig {
            payload_variant: Some(module_config::PayloadVariant::Mqtt(module_config::MqttConfig {
                enabled: true,
                address: "mqtt.ejemplo".into(),
                ..Default::default()
            })),
        };
        let ch = protobufs::Channel {
            index: 1,
            role: 2,
            settings: Some(protobufs::ChannelSettings { name: "Costa".into(), psk: vec![1, 2, 3], ..Default::default() }),
        };
        let user = protobufs::User { long_name: "Prueba".into(), short_name: "PRB".into(), ..Default::default() };
        let v = serde_json::json!({
            "malla_copia": 1,
            "config": { "lora": lora },
            "module_config": { "mqtt": mqtt },
            "channels": [ch],
            "owner": user,
        });
        let dir = std::env::temp_dir().join(format!("malla-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("copia.json");
        std::fs::write(&f, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        let (list, resumen) = parse_backup(&f).expect("se lee").ordenes(false);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(list.len(), 4, "{resumen}");
        assert!(list.contains(&P::SetConfig(lora)));
        assert!(list.contains(&P::SetModuleConfig(mqtt)));
        assert!(list.contains(&P::SetChannel(ch)));
        assert!(list.contains(&P::SetOwner(user)));
    }

    #[test]
    fn copia_de_otro_nodo_sin_su_identidad() {
        let lora = protobufs::Config {
            payload_variant: Some(config::PayloadVariant::Lora(config::LoRaConfig { hop_limit: 3, ..Default::default() })),
        };
        let sec = protobufs::Config {
            payload_variant: Some(config::PayloadVariant::Security(config::SecurityConfig {
                private_key: vec![7; 32],
                public_key: vec![9; 32],
                ..Default::default()
            })),
        };
        let v = serde_json::json!({
            "malla_copia": 1,
            "tipo": "completa",
            "nodo": "!1234abcd",
            "config": { "lora": lora, "security": sec },
        });
        let f = std::env::temp_dir().join(format!("malla-prueba-identidad-{}.json", std::process::id()));
        std::fs::write(&f, serde_json::to_string(&v).unwrap()).unwrap();
        let copia = parse_backup(&f).expect("se lee");
        std::fs::remove_file(&f).ok();
        assert_eq!(copia.nodo.as_deref(), Some("!1234abcd"));
        let es_seguridad = |p: &P| matches!(p, P::SetConfig(c) if matches!(c.payload_variant, Some(config::PayloadVariant::Security(_))));

        // Otro nodo (o la copia no lo dice): todo menos la seguridad.
        let (otro, resumen) = copia.ordenes(false);
        assert!(!otro.iter().any(es_seguridad), "{resumen}");
        assert!(otro.contains(&P::SetConfig(lora.clone())));
        assert_eq!(resumen, "1 secciones de radio");

        // El mismo nodo: se restaura entera, con su identidad.
        let (mismo, _) = copia.ordenes(true);
        assert!(mismo.contains(&P::SetConfig(sec)));
        assert!(mismo.contains(&P::SetConfig(lora)));
    }
}
