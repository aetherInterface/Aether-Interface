use super::*;
pub(super) fn execute_siri_command(app: &mut AppState, raw_text: &str) {
    let intents = parse_siri_chain(raw_text);
    let live = app
        .media_svc
        .state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let net = app.net.lock().map(|g| g.clone()).unwrap_or_default();

    let mut replies: Vec<String> = Vec::new();
    let mut any_speak = false;
    let mut last_col = app.cfg.accent_rgb();

    for intent in intents {
        if let Some((reply, speak, col)) = execute_single_siri_intent(app, intent, &live, &net) {
            if !reply.is_empty() {
                replies.push(reply);
            }
            any_speak |= speak;
            last_col = col;
        } else {
            return;
        }
    }

    let combined = replies.join(" · ");
    app.siri
        .speak_and_show(raw_text, &combined, last_col, any_speak && !app.cfg.dnd_enabled);
    app.island.mark_dirty();
    if !app.pending_actions.is_empty() {
        process_actions_inner(app);
    }
}

pub(super) fn execute_single_siri_intent(
    app: &mut AppState,
    intent: SiriIntent,
    live: &crate::media_audio::LiveSystemState,
    net: &SharedNetState,
) -> Option<(String, bool, [u8; 3])> {
    let lang = app.cfg.language;
    let accent = app.cfg.accent_rgb();

    let (reply, speak, col): (String, bool, [u8; 3]) = match intent {
        // 🎵 Music & Songs
        SiriIntent::PlaySong { query, force_youtube } => {
            let platform = play_song_on_pc(&query, force_youtube);
            let msg = match lang {
                Language::Es => format!("Poniendo «{}» en {}", query, platform),
                Language::En => format!("Playing «{}» on {}", query, platform),
            };
            (msg, true, [250, 88, 106])
        }
        SiriIntent::MediaPlayPause => {
            app.media_svc.send(AudioCommand::MediaPlayPause);
            let msg = if live.media.is_playing {
                tr(lang, "Música en pausa", "Music paused")
            } else {
                tr(lang, "Reproduciendo música", "Playing music")
            };
            (msg.into(), false, [250, 88, 106])
        }
        SiriIntent::MediaNext => {
            app.media_svc.send(AudioCommand::MediaNext);
            (tr(lang, "Siguiente canción", "Next track").into(), false, [250, 88, 106])
        }
        SiriIntent::MediaPrev => {
            app.media_svc.send(AudioCommand::MediaPrev);
            (tr(lang, "Canción anterior", "Previous track").into(), false, [250, 88, 106])
        }
        SiriIntent::MediaWhatIsPlaying => {
            let msg = if live.media.has_session && !live.media.title.is_empty() {
                if live.media.artist.is_empty() {
                    match lang {
                        Language::Es => format!("Está sonando {}", live.media.title),
                        Language::En => format!("Now playing {}", live.media.title),
                    }
                } else {
                    match lang {
                        Language::Es => format!("Está sonando {} de {}", live.media.title, live.media.artist),
                        Language::En => format!("Now playing {} by {}", live.media.title, live.media.artist),
                    }
                }
            } else {
                tr(lang, "Ahora mismo no hay música reproduciéndose", "Nothing is playing right now").into()
            };
            (msg, true, [250, 88, 106])
        }
        SiriIntent::MediaSwitchPlayer => {
            app.media_svc.send(AudioCommand::MediaNextSession);
            (tr(lang, "Reproductor cambiado", "Switched media player").into(), false, accent)
        }

        // 🔊 Per-App WASAPI Volume & Mute ("baja el volumen de Spotify", "pon Discord al 30%", "silencia Chrome")
        SiriIntent::AppVolumeDelta { app_query, delta } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                let next = (sess.volume + delta).clamp(0.0, 1.0);
                app.media_svc.send(AudioCommand::SetAppVolume(sess.pids.clone(), next));
                let pct = (next * 100.0).round() as u32;
                let msg = match lang {
                    Language::Es => format!("Volumen de {} al {}%", sess.name, pct),
                    Language::En => format!("{} volume set to {}%", sess.name, pct),
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» abierto en el mezclador", app_query),
                    Language::En => format!("Couldn't find «{}» in the audio mixer", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::AppVolumeSet { app_query, pct } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                let v = pct.clamp(0.0, 1.0);
                app.media_svc.send(AudioCommand::SetAppVolume(sess.pids.clone(), v));
                let p = (v * 100.0).round() as u32;
                let msg = match lang {
                    Language::Es => format!("{} al {}%", sess.name, p),
                    Language::En => format!("{} set to {}%", sess.name, p),
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» en el mezclador de audio", app_query),
                    Language::En => format!("Couldn't find «{}» in audio mixer", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::AppMute { app_query } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                app.media_svc.send(AudioCommand::ToggleAppMute(sess.pids.clone()));
                let msg = if sess.muted {
                    match lang {
                        Language::Es => format!("Sonido de {} activado", sess.name),
                        Language::En => format!("Unmuted {}", sess.name),
                    }
                } else {
                    match lang {
                        Language::Es => format!("{} silenciado", sess.name),
                        Language::En => format!("Muted {}", sess.name),
                    }
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» con audio activo", app_query),
                    Language::En => format!("Couldn't find «{}» with active audio", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }

        // Master Volume, Mic & Audio Output Switching
        SiriIntent::MasterVolumeDelta(delta) => {
            let next = (live.master_volume + delta).clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMasterVolume(next));
            let pct = (next * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Volumen al", "Volume at"), pct), false, accent)
        }
        SiriIntent::MasterVolumeSet(v) => {
            let nv = v.clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMasterVolume(nv));
            let pct = (nv * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Volumen al", "Volume at"), pct), true, accent)
        }
        SiriIntent::MasterMute => {
            app.media_svc.send(AudioCommand::ToggleMasterMute);
            let msg = if live.master_muted {
                tr(lang, "Sonido activado", "Audio unmuted")
            } else {
                tr(lang, "PC silenciado", "PC muted")
            };
            (msg.into(), false, accent)
        }
        SiriIntent::MicVolumeDelta(delta) => {
            let next = (live.mic_volume + delta).clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMicVolume(next));
            let pct = (next * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Micrófono al", "Mic at"), pct), true, [255, 159, 10])
        }
        SiriIntent::MicVolumeSet(v) => {
            let nv = v.clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMicVolume(nv));
            let pct = (nv * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Micrófono al", "Mic at"), pct), true, [255, 159, 10])
        }
        SiriIntent::MicMute => {
            app.media_svc.send(AudioCommand::ToggleMicMute);
            let msg = if live.mic_muted {
                tr(lang, "Micrófono activado", "Microphone unmuted")
            } else {
                tr(lang, "Micrófono silenciado", "Microphone muted")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::SwitchAudioOutput(hint) => {
            let target = if hint == "head" {
                live.output_devices.iter().find(|d| {
                    let n = normalize_voice(&d.name);
                    n.contains("auricular") || n.contains("head") || n.contains("casco") || n.contains("usb")
                })
            } else if hint == "speaker" {
                live.output_devices.iter().find(|d| {
                    let n = normalize_voice(&d.name);
                    n.contains("altavoz") || n.contains("speaker") || n.contains("monitor") || n.contains("nvidia") || n.contains("hdmi")
                })
            } else {
                live.output_devices.iter().find(|d| !d.is_default)
            };
            if let Some(dev) = target {
                app.media_svc.send(AudioCommand::SetDefaultAudioDevice(dev.id.clone()));
                let msg = match lang {
                    Language::Es => format!("Audio cambiado a {}", dev.name),
                    Language::En => format!("Audio switched to {}", dev.name),
                };
                (msg, true, [48, 209, 88])
            } else {
                (tr(lang, "No encontré otra salida de audio conectada", "No matching audio output found").into(), true, [255, 159, 10])
            }
        }

        // 🚀 Open / Close ANY Installed App
        SiriIntent::OpenApp(query) => {
            if let Some((name, path, args)) = resolve_builtin_app_alias(&query) {
                launch_path(path, args);
                let msg = match lang {
                    Language::Es => format!("Abriendo {}", name),
                    Language::En => format!("Opening {}", name),
                };
                (msg, true, accent)
            } else if let Some((name, path, args)) = app.spotlight.find_installed_app(&query) {
                launch_path(&path, &args);
                let msg = match lang {
                    Language::Es => format!("Abriendo {}", name),
                    Language::En => format!("Opening {}", name),
                };
                (msg, true, accent)
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré la aplicación «{}»", query),
                    Language::En => format!("Couldn't find app «{}»", query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::CloseApp(query) => {
            let q = normalize_voice(&query);
            let wins = collect_open_windows(app.own_pid);
            let mut closed_name = None;
            for w in wins {
                let t = normalize_voice(&w.title);
                let p = normalize_voice(&w.exe_path);
                if t.contains(&q) || p.contains(&q) {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(w.hwnd as *mut _),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    if closed_name.is_none() {
                        closed_name = Some(w.title);
                    }
                }
            }
            if let Some(name) = closed_name {
                let short: String = name.chars().take(28).collect();
                let msg = match lang {
                    Language::Es => format!("Cerrando {}", short),
                    Language::En => format!("Closing {}", short),
                };
                (msg, true, [255, 105, 97])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» abierto", query),
                    Language::En => format!("«{}» doesn't seem to be open", query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::SnapWindow(dir) => {
            app.pending_actions.push(AppAction::SnapWindow(dir));
            (tr(lang, "Ventana encajada", "Window snapped").into(), false, accent)
        }
        SiriIntent::MinimizeActiveWindow => {
            unsafe {
                let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
                if !fg.0.is_null() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        fg,
                        windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
                    );
                }
            }
            (tr(lang, "Ventana minimizada", "Window minimized").into(), false, accent)
        }
        SiriIntent::ShowDesktop => {
            launch_path("powershell.exe", "-NoProfile -WindowStyle Hidden -Command \"(New-Object -ComObject Shell.Application).MinimizeAll()\"");
            (tr(lang, "Mostrando el escritorio", "Showing desktop").into(), false, accent)
        }

        // ⏱️ Timers, Clock & Date
        SiriIntent::StartTimer(secs) => {
            app.timer.start_seconds(secs);
            app.widgets.mark_dirty(WidgetKind::Timer);
            let msg = if secs >= 3600 {
                let h = secs / 3600;
                match lang {
                    Language::Es => format!("Temporizador de {} h iniciado", h),
                    Language::En => format!("Timer set for {} hour(s)", h),
                }
            } else if secs >= 60 {
                let m = secs / 60;
                match lang {
                    Language::Es => format!("Temporizador de {} minutos iniciado", m),
                    Language::En => format!("Timer set for {} minutes", m),
                }
            } else {
                match lang {
                    Language::Es => format!("Temporizador de {} segundos iniciado", secs),
                    Language::En => format!("Timer set for {} seconds", secs),
                }
            };
            (msg, true, [255, 159, 10])
        }
        SiriIntent::PauseTimer => {
            app.timer.toggle_pause();
            app.widgets.mark_dirty(WidgetKind::Timer);
            let msg = if app.timer.running {
                tr(lang, "Temporizador reanudado", "Timer resumed")
            } else {
                tr(lang, "Temporizador en pausa", "Timer paused")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::CancelTimer => {
            app.timer.reset();
            app.widgets.mark_dirty(WidgetKind::Timer);
            (tr(lang, "Temporizador cancelado", "Timer cancelled").into(), true, [255, 159, 10])
        }
        SiriIntent::QueryTimer => {
            let msg = if app.timer.is_active() {
                match lang {
                    Language::Es => format!("Quedan {}", app.timer.formatted_mm_ss()),
                    Language::En => format!("{} remaining", app.timer.formatted_mm_ss()),
                }
            } else {
                tr(lang, "No hay ningún temporizador activo", "No active timer").into()
            };
            (msg, true, [255, 159, 10])
        }
        SiriIntent::StopwatchStart => {
            app.timer.sw_start();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            (tr(lang, "Cronómetro iniciado", "Stopwatch started").into(), true, [56, 189, 248])
        }
        SiriIntent::StopwatchStop => {
            app.timer.sw_stop();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            let msg = match lang {
                Language::Es => format!("Cronómetro en pausa ({})", app.timer.formatted_stopwatch()),
                Language::En => format!("Stopwatch paused ({})", app.timer.formatted_stopwatch()),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::StopwatchLap => {
            app.timer.sw_record_lap();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            let msg = match lang {
                Language::Es => format!("Vuelta {} registrada ({})", app.timer.sw_laps.len(), app.timer.formatted_stopwatch()),
                Language::En => format!("Lap {} recorded ({})", app.timer.sw_laps.len(), app.timer.formatted_stopwatch()),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::StopwatchReset => {
            app.timer.sw_reset();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            (tr(lang, "Cronómetro reiniciado", "Stopwatch reset").into(), true, [56, 189, 248])
        }
        SiriIntent::TellTime => {
            let lt = unsafe { GetLocalTime() };
            let msg = match lang {
                Language::Es => format!("Son las {:02}:{:02}", lt.wHour, lt.wMinute),
                Language::En => format!("It's {:02}:{:02}", lt.wHour, lt.wMinute),
            };
            (msg, true, accent)
        }
        SiriIntent::TellDate => {
            let lt = unsafe { GetLocalTime() };
            let d = format_iphone_date(lt.wDayOfWeek, lt.wDay, lt.wMonth, lang);
            let msg = match lang {
                Language::Es => format!("Hoy es {}", d),
                Language::En => format!("Today is {}", d),
            };
            (msg, true, accent)
        }

        // 🌤️ Weather, Stocks, Notes & Reminders
        SiriIntent::TellWeather => {
            let w = &net.weather;
            if w.city.is_empty() {
                return Some((tr(lang, "El clima no está disponible", "Weather is unavailable").into(), true, [56, 189, 248]));
            }
            let msg = match lang {
                Language::Es => format!(
                    "En {} hay {:.0}°, {} (Máx {:.0}° · Mín {:.0}°)",
                    w.city,
                    app.cfg.display_temp(w.temp_c),
                    w.condition,
                    app.cfg.display_temp(w.high_c),
                    app.cfg.display_temp(w.low_c)
                ),
                Language::En => format!(
                    "In {} it's {:.0}°, {} (H:{:.0}° L:{:.0}°)",
                    w.city,
                    app.cfg.display_temp(w.temp_c),
                    w.condition,
                    app.cfg.display_temp(w.high_c),
                    app.cfg.display_temp(w.low_c)
                ),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::TellStocks => {
            let summary: Vec<String> = net
                .stocks
                .iter()
                .take(3)
                .map(|s| format!("{} ${:.1} ({:+.1}%)", s.symbol, s.price, s.change_pct))
                .collect();
            let msg = if summary.is_empty() {
                tr(lang, "Sin acciones configuradas", "No stock tickers configured").into()
            } else {
                summary.join(" · ")
            };
            (msg, true, [48, 209, 88])
        }
        SiriIntent::AddReminder(txt) => {
            app.cfg.reminders.insert(0, ReminderItem { text: txt.clone(), done: false });
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Reminders);
            app.widgets.mark_dirty(WidgetKind::Calendar);
            let msg = match lang {
                Language::Es => format!("Recordatorio añadido: {}", txt),
                Language::En => format!("Added reminder: {}", txt),
            };
            (msg, true, [10, 132, 255])
        }
        SiriIntent::ListReminders => {
            let pending: Vec<&str> = app
                .cfg
                .reminders
                .iter()
                .filter(|r| !r.done)
                .take(3)
                .map(|r| r.text.as_str())
                .collect();
            let msg = if pending.is_empty() {
                tr(lang, "No tienes recordatorios pendientes", "You have no pending reminders").into()
            } else {
                match lang {
                    Language::Es => format!("Pendientes: {}", pending.join(", ")),
                    Language::En => format!("Pending: {}", pending.join(", ")),
                }
            };
            (msg, true, [10, 132, 255])
        }
        SiriIntent::ClearDoneReminders => {
            app.cfg.reminders.retain(|r| !r.done);
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Reminders);
            (tr(lang, "Recordatorios completados limpiados", "Cleared completed reminders").into(), true, [48, 209, 88])
        }
        SiriIntent::AddNote(txt) => {
            if !app.cfg.note_text.is_empty() && !app.cfg.note_text.ends_with('\n') {
                app.cfg.note_text.push('\n');
            }
            app.cfg.note_text.push_str(&format!("• {}", txt));
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Notes);
            let msg = match lang {
                Language::Es => format!("Anotado: {}", txt),
                Language::En => format!("Noted: {}", txt),
            };
            (msg, true, [246, 192, 34])
        }

        // 💻 Aether Shell & PC System Control
        SiriIntent::LockPc => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::LockPc);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::ChangeWallpaper(hint) => {
            let next_idx = if let Some(h) = hint {
                WALLPAPER_PRESETS
                    .iter()
                    .position(|p| {
                        normalize_voice(p.name_es).contains(&h) || normalize_voice(p.name_en).contains(&h)
                    })
                    .unwrap_or((app.cfg.active_wallpaper_preset + 1) % WALLPAPER_PRESETS.len())
            } else {
                (app.cfg.active_wallpaper_preset + 1) % 8
            };
            let name = match lang {
                Language::Es => WALLPAPER_PRESETS[next_idx].name_es,
                Language::En => WALLPAPER_PRESETS[next_idx].name_en,
            };
            app.pending_actions.push(AppAction::ApplyWallpaperPreset(next_idx));
            let msg = match lang {
                Language::Es => format!("Fondo 4K cambiado a {}", name),
                Language::En => format!("4K wallpaper changed to {}", name),
            };
            (msg, true, WALLPAPER_PRESETS[next_idx].accent_rgb)
        }
        SiriIntent::ToggleWidgets(target) => {
            let next = target.unwrap_or(!app.cfg.show_widgets);
            if next != app.cfg.show_widgets {
                app.pending_actions.push(AppAction::ToggleWidgets);
            }
            let msg = if next {
                tr(lang, "Widgets visibles", "Widgets shown")
            } else {
                tr(lang, "Widgets ocultos", "Widgets hidden")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleDock(target) => {
            let next = target.unwrap_or(!app.cfg.show_dock);
            if next != app.cfg.show_dock {
                app.pending_actions.push(AppAction::ToggleDock);
            }
            let msg = if next {
                tr(lang, "Dock visible", "Dock shown")
            } else {
                tr(lang, "Dock oculto", "Dock hidden")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleTaskbar(hide_opt) => {
            let next_hide = hide_opt.unwrap_or(!app.cfg.hide_taskbar);
            if next_hide != app.cfg.hide_taskbar {
                app.pending_actions.push(AppAction::ToggleTaskbar);
            }
            let msg = if next_hide {
                tr(lang, "Barra de tareas oculta", "Windows taskbar hidden")
            } else {
                tr(lang, "Barra de tareas visible", "Windows taskbar shown")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleZenMode(hide_opt) => {
            let next_hide = hide_opt.unwrap_or(!app.cfg.hide_desktop_icons);
            if next_hide != app.cfg.hide_desktop_icons {
                app.pending_actions.push(AppAction::ToggleDesktopIcons);
            }
            let msg = if next_hide {
                tr(lang, "Modo Zen activado", "Zen mode enabled")
            } else {
                tr(lang, "Iconos del escritorio visibles", "Desktop icons shown")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleCaffeine(on_opt) => {
            let next = on_opt.unwrap_or(!app.keep_awake);
            if next != app.keep_awake {
                app.pending_actions.push(AppAction::ToggleKeepAwake);
            }
            let msg = if next {
                tr(lang, "Modo Café activado", "Caffeine mode on")
            } else {
                tr(lang, "Modo Café desactivado", "Caffeine mode off")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::ToggleDoNotDisturb(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.dnd_enabled);
            if next != app.cfg.dnd_enabled {
                app.pending_actions.push(AppAction::ToggleDoNotDisturb);
            }
            let msg = if next {
                tr(lang, "Modo No Molestar activado", "Do Not Disturb enabled")
            } else {
                tr(lang, "Modo No Molestar desactivado", "Do Not Disturb disabled")
            };
            (msg.into(), true, [138, 92, 255])
        }
        SiriIntent::ToggleNightShift(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.night_shift_enabled);
            if next != app.cfg.night_shift_enabled {
                app.pending_actions.push(AppAction::ToggleNightShift);
            }
            let msg = if next {
                tr(lang, "Luz Nocturna activada", "Night Shift enabled")
            } else {
                tr(lang, "Luz Nocturna desactivada", "Night Shift disabled")
            };
            (msg.into(), true, [255, 168, 52])
        }
        SiriIntent::ToggleGameMode(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.block_win_key_in_games);
            if next != app.cfg.block_win_key_in_games {
                app.pending_actions.push(AppAction::ToggleGameModeWinLock);
            }
            let msg = if next {
                tr(lang, "Modo Juego activado", "Game Mode enabled")
            } else {
                tr(lang, "Modo Juego desactivado", "Game Mode disabled")
            };
            (msg.into(), true, [48, 209, 88])
        }
        SiriIntent::OpenControlCenter => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::ToggleControlCenter);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenMissionControl => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::ToggleMissionControl);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::BrightnessSet(pct) => {
            let clamped = pct.clamp(5, 100);
            app.control_center.set_brightness_pct(clamped);
            app.osd_hud
                .trigger(OsdKind::Brightness(clamped), &app.cfg, app.is_true_fullscreen);
            let msg = match lang {
                Language::Es => format!("Brillo al {}%", clamped),
                Language::En => format!("Brightness set to {}%", clamped),
            };
            (msg, true, [255, 204, 0])
        }
        SiriIntent::BrightnessDelta(delta) => {
            let cur = app.control_center.current_brightness_pct() as i32;
            let next = (cur + delta as i32).clamp(5, 100) as u8;
            app.control_center.set_brightness_pct(next);
            app.osd_hud
                .trigger(OsdKind::Brightness(next), &app.cfg, app.is_true_fullscreen);
            let msg = match lang {
                Language::Es => format!("Brillo al {}%", next),
                Language::En => format!("Brightness at {}%", next),
            };
            (msg, true, [255, 204, 0])
        }
        SiriIntent::TakeScreenshot => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::CaptureStudioScreenshot);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenSpotlight => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::OpenSpotlight);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenLaunchpad => {
            app.siri.cancel();
            if !app.lock_screen.is_open() {
                app.launchpad.open(&app.cfg);
            }
            return None;
        }
        SiriIntent::ToggleTempUnit(f_opt) => {
            let want_f = f_opt.unwrap_or(!app.cfg.use_fahrenheit);
            if want_f != app.cfg.use_fahrenheit {
                app.pending_actions.push(AppAction::ToggleTempUnit);
            }
            let msg = if want_f {
                tr(lang, "Temperatura en Fahrenheit", "Switched to Fahrenheit")
            } else {
                tr(lang, "Temperatura en Celsius", "Switched to Celsius")
            };
            (msg.into(), true, [56, 189, 248])
        }
        SiriIntent::TileSideBySide => {
            let wins = collect_open_windows(app.own_pid);
            if wins.len() >= 2 {
                let h0 = wins[0].hwnd;
                let h1 = wins[1].hwnd;
                focus_window_hwnd(h1);
                let _ = snap_window_hwnd(HWND(h1 as *mut _), app.own_pid, 1, None);
                focus_window_hwnd(h0);
                let _ = snap_window_hwnd(HWND(h0 as *mut _), app.own_pid, 0, None);
                (tr(lang, "Ventanas divididas 50/50", "Tiled two windows side-by-side").into(), true, [48, 209, 88])
            } else {
                (tr(lang, "Necesitas al menos dos ventanas abiertas", "Open at least two windows to tile").into(), true, [255, 159, 10])
            }
        }
        SiriIntent::ToggleHotCorners(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.hot_corners_enabled);
            app.cfg.hot_corners_enabled = next;
            app.cfg.save();
            app.settings.dirty = true;
            let msg = if next {
                tr(lang, "Esquinas activas macOS activadas", "macOS Hot Corners enabled")
            } else {
                tr(lang, "Esquinas activas macOS desactivadas", "macOS Hot Corners disabled")
            };
            (msg.into(), true, [48, 209, 88])
        }
        SiriIntent::OpenSettings => {
            app.pending_actions.push(AppAction::OpenSettings);
            (tr(lang, "Abriendo Ajustes de Aether", "Opening Aether Settings").into(), false, accent)
        }
        SiriIntent::ToggleTrayPopover => {
            app.pending_actions.push(AppAction::ToggleTrayPopover);
            (tr(lang, "Mostrando procesos en segundo plano", "Showing background processes").into(), false, accent)
        }
        SiriIntent::SetPowerPlan(plan) => {
            app.pending_actions.push(AppAction::SetPowerPlan(plan));
            (
                format!("{}: {}", tr(lang, "Plan de energía", "Power plan"), plan.label(lang)),
                true,
                plan.accent_rgb(),
            )
        }
        SiriIntent::OpenColorPicker => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::StartColorPicker);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenClipboard => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::OpenSpotlightClipboard);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::SystemStatus => {
            let t = &live.telemetry;
            let msg = format!(
                "CPU {:.0}% · RAM {}% · ↓ {} · Aether {:.0} MB",
                t.sys_cpu_pct,
                t.sys_ram_pct,
                format_net_speed(t.net_down_kbps),
                t.own_ram_mb
            );
            (msg, true, [48, 209, 88])
        }
        SiriIntent::BatteryStatus => {
            let t = &live.telemetry;
            let msg = if t.has_battery {
                match lang {
                    Language::Es => format!(
                        "Batería al {}%{}",
                        t.battery_pct,
                        if t.is_charging { " (cargando)" } else { "" }
                    ),
                    Language::En => format!(
                        "Battery at {}%{}",
                        t.battery_pct,
                        if t.is_charging { " (charging)" } else { "" }
                    ),
                }
            } else {
                tr(lang, "Tu PC está conectado a corriente sin batería", "PC is running on AC power").into()
            };
            (msg, true, [48, 209, 88])
        }
        SiriIntent::EmptyRecycleBin => {
            app.pending_actions.push(AppAction::EmptyTrash);
            (tr(lang, "Vaciando la papelera", "Emptying recycle bin").into(), true, [255, 105, 97])
        }
        SiriIntent::SleepPc => {
            launch_path("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0");
            (tr(lang, "Suspendiendo el PC...", "Putting PC to sleep...").into(), true, accent)
        }

        // 🧮 Math, Web Search & Classic iPhone Siri Fun
        SiriIntent::MathCalc(val, expr) => {
            let res_str = if (val - val.round()).abs() < 1e-6 {
                format!("{:.0}", val.round())
            } else {
                format!("{:.2}", val)
            };
            copy_text_to_clipboard(&res_str);
            (format!("{} = {}", expr, res_str), true, accent)
        }
        SiriIntent::WebSearch { query, engine } => {
            let enc = url_encode_simple(&query);
            let (url, eng_name) = match engine {
                SearchEngine::Google => (format!("https://www.google.com/search?q={}", enc), "Google"),
                SearchEngine::YouTube => (format!("https://www.youtube.com/results?search_query={}", enc), "YouTube"),
                SearchEngine::Wikipedia => (
                    format!(
                        "https://{}.wikipedia.org/wiki/Special:Search?search={}",
                        if lang == Language::Es { "es" } else { "en" },
                        enc
                    ),
                    "Wikipedia",
                ),
                SearchEngine::Spotify => (format!("spotify:search:{}", enc), "Spotify"),
            };
            launch_path(&url, "");
            let msg = match lang {
                Language::Es => format!("Buscando «{}» en {}", query, eng_name),
                Language::En => format!("Searching «{}» on {}", query, eng_name),
            };
            (msg, true, accent)
        }
        SiriIntent::FlipCoin => {
            let ticks = unsafe { GetTickCount64() };
            let heads = (ticks / 7) % 2 == 0;
            let msg = if heads {
                tr(lang, "Ha salido Cara", "It's Heads")
            } else {
                tr(lang, "Ha salido Cruz", "It's Tails")
            };
            (msg.into(), true, [246, 192, 34])
        }
        SiriIntent::RollDice => {
            let ticks = unsafe { GetTickCount64() };
            let n = ((ticks.wrapping_mul(2654435761) >> 16) % 6) + 1;
            let msg = match lang {
                Language::Es => format!("Has sacado un {}", n),
                Language::En => format!("You rolled a {}", n),
            };
            (msg, true, [176, 108, 255])
        }
        SiriIntent::RandomNumber(lo, hi) => {
            let ticks = unsafe { GetTickCount64() };
            let span = (hi - lo + 1).max(1) as u64;
            let n = lo + ((ticks.wrapping_mul(1103515245) >> 12) % span) as i32;
            let msg = match lang {
                Language::Es => format!("Tu número es el {}", n),
                Language::En => format!("Your number is {}", n),
            };
            (msg, true, [176, 108, 255])
        }
        SiriIntent::TellJoke => (app.siri.next_joke(lang).to_string(), true, [255, 168, 52]),
        SiriIntent::Greeting => (
            tr(lang, "¡Hola! ¿En qué te ayudo hoy?", "Hey! How can I help you?").into(),
            true,
            accent,
        ),
        SiriIntent::Thanks => (
            tr(lang, "¡Para eso estoy!", "You're welcome!").into(),
            true,
            [48, 209, 88],
        ),
        SiriIntent::HelpCapabilities => (
            tr(
                lang,
                "Puedo abrir apps, controlar volumen por app, cambiar canciones, poner timers, clima y bloquear tu PC.",
                "I can open apps, adjust per-app volume, change songs, set timers, check weather and lock your PC.",
            )
            .into(),
            true,
            accent,
        ),
        SiriIntent::Cancel => {
            app.siri.cancel();
            app.island.mark_dirty();
            return None;
        }
        SiriIntent::Unknown(orig) => {
            let msg = match lang {
                Language::Es => format!("No entendí «{}». Prueba «abre Spotify» o «baja el volumen de...»", orig),
                Language::En => format!("Didn't catch «{}». Try «open Spotify» or «volume down»", orig),
            };
            (msg, true, [255, 159, 10])
        }
    };

    Some((reply, speak, col))
}
