use super::*;
pub(super) fn process_actions_inner(app: &mut AppState) {
    let actions = std::mem::take(&mut app.pending_actions);
    for act in actions {
        match act {
            AppAction::OpenFinder => {
                if app.lock_screen.is_open() { continue; }
                app.spotlight.close();
                app.control_center.close();
                app.launchpad.close();
                launch_path("explorer.exe", "");
            }
            AppAction::OpenSettings => {
                if app.lock_screen.is_open() { continue; }
                app.spotlight.close();
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.settings.open(&app.cfg, None);
            }
            AppAction::OpenLaunchpad => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.dock_preview.close();
                app.spotlight.close();
                app.launchpad.toggle(&app.cfg);
            }
            AppAction::SetAppearanceMode(mode) => {
                app.cfg.appearance_mode = mode;
                let light = app.cfg.is_light_mode();
                app.cfg.dock_material = if light {
                    DockMaterial::FrostLight
                } else {
                    DockMaterial::LiquidGlass
                };
                app.cfg.save();
                set_windows_dark_mode(!light);
                app.dock.mark_dirty();
                app.menu_bar.mark_dirty();
                app.control_center.dirty = true;
                app.spotlight.dirty = true;
                app.settings.dirty = true;
                app.widgets.mark_all_dirty();
                app.island.mark_dirty();
                app.island.show_toast(
                    format!(
                        "{}: {}",
                        tr(app.cfg.language, "Apariencia", "Appearance"),
                        mode.label(app.cfg.language)
                    ),
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::ToggleSystemDarkMode => {
                let next_mode = if app.cfg.is_light_mode() {
                    AppearanceMode::Dark
                } else {
                    AppearanceMode::Light
                };
                app.pending_actions.push(AppAction::SetAppearanceMode(next_mode));
            }
            AppAction::ApplyLiquidGlassStyle => {
                let mon = app.last_primary_mon;
                app.wallpaper_glass.ensure_fresh(
                    &app.gfx,
                    mon.right - mon.left,
                    mon.bottom - mon.top,
                    app.cfg.glass_blur,
                    false,
                );
                app.dock.mark_dirty();
                app.menu_bar.mark_dirty();
                app.control_center.dirty = true;
                app.spotlight.dirty = true;
                app.settings.dirty = true;
                app.widgets.mark_all_dirty();
                app.island.mark_dirty();
            }
            AppAction::OpenSettingsTab(idx) => {
                if app.lock_screen.is_open() { continue; }
                app.spotlight.close();
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                let tab = match idx {
                    1 => SettingsTab::Appearance,
                    2 => SettingsTab::Dock,
                    3 => SettingsTab::Island,
                    4 => SettingsTab::Widgets,
                    5 => SettingsTab::Wallpapers,
                    6 => SettingsTab::Updates,
                    _ => SettingsTab::General,
                };
                app.settings.open(&app.cfg, Some(tab));
            }
            AppAction::OpenSpotlight => {
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.spotlight.toggle(&app.cfg, app.own_pid);
            }
            AppAction::OpenSpotlightClipboard => {
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.spotlight.open_with_query(&app.cfg, app.own_pid, "clip ");
            }
            AppAction::ToggleControlCenter => {
                if app.lock_screen.is_open() { continue; }
                app.spotlight.close();
                app.launchpad.close();
                app.mission_control.close();
                app.power_dialog.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.control_center.toggle(&app.cfg);
            }
            AppAction::ToggleTrayPopover => {
                app.control_center.close();
                app.spotlight.close();
                app.tray_capsule.toggle_popover(app.own_pid);
            }
            AppAction::SetPowerPlan(plan) => {
                set_windows_power_plan(plan);
                app.widgets.set_active_power_plan(plan);
                app.island.active_power_plan = plan;
                app.island.mark_dirty();
                app.osd_hud.trigger(OsdKind::PowerPlan(plan), &app.cfg, false);
                app.island.show_toast(
                    format!("{}: {}", tr(app.cfg.language, "Plan", "Power"), plan.label(app.cfg.language)),
                    plan.accent_rgb(),
                );
            }
            AppAction::ResetAllDefaults => {
                let lang_keep = app.cfg.language;
                app.cfg = AppConfig::default();
                app.cfg.language = lang_keep;
                app.cfg.save();
                app.pending_actions.push(AppAction::ApplyConfigChanges);
                app.pending_actions.push(AppAction::SyncWidgetsVisibility);
                app.pending_actions.push(AppAction::ApplyNightShiftStrength);
                app.pending_actions.push(AppAction::ApplyMacosCursorScale);
                app.pending_actions.push(AppAction::SyncSiriConfig);
                app.settings.dirty = true;
                app.island.show_toast(
                    tr(app.cfg.language, "Ajustes restablecidos de fábrica", "All defaults restored").into(),
                    [48, 209, 88],
                );
            }
            AppAction::ToggleMissionControl => {
                app.launchpad.close();
                app.spotlight.close();
                app.alt_tab.cancel();
                app.control_center.close();
                app.power_dialog.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.mission_control.toggle(app.own_pid);
            }
            AppAction::OpenPowerDialog => {
                app.launchpad.close();
                app.mission_control.close();
                app.control_center.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.power_dialog.open();
            }
            AppAction::PowerSleep => {
                launch_path("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0");
            }
            AppAction::PowerRestart => {
                app.menu_bar.unregister_appbar();
                restore_all_windows_ui();
                launch_path("shutdown.exe", "/r /t 0");
            }
            AppAction::PowerShutdown => {
                app.menu_bar.unregister_appbar();
                restore_all_windows_ui();
                launch_path("shutdown.exe", "/s /t 0");
            }
            AppAction::ToggleDoNotDisturb => {
                app.cfg.dnd_enabled = !app.cfg.dnd_enabled;
                app.cfg.save();
                app.control_center.dirty = true;
                app.menu_bar.mark_dirty();
                app.osd_hud
                    .trigger(OsdKind::FocusDnd(app.cfg.dnd_enabled), &app.cfg, app.is_true_fullscreen);
                app.island.show_toast(
                    if app.cfg.dnd_enabled {
                        tr(app.cfg.language, "No Molestar activado", "Do Not Disturb ON").into()
                    } else {
                        tr(app.cfg.language, "No Molestar desactivado", "Do Not Disturb OFF").into()
                    },
                    [138, 92, 255],
                );
            }
            AppAction::ToggleNightShift => {
                app.cfg.night_shift_enabled = !app.cfg.night_shift_enabled;
                app.cfg.save();
                gamma_filter::apply_night_shift(app.cfg.night_shift_enabled, app.cfg.night_shift_strength);
                app.control_center.dirty = true;
                app.settings.dirty = true;
                app.menu_bar.mark_dirty();
                app.widgets.mark_dirty(WidgetKind::GamingHub);
                app.osd_hud.trigger(
                    OsdKind::NightShift(app.cfg.night_shift_enabled),
                    &app.cfg,
                    app.is_true_fullscreen,
                );
                app.island.show_toast(
                    if app.cfg.night_shift_enabled {
                        tr(app.cfg.language, "Luz Nocturna activada (filtro cálido)", "Night Shift enabled (warm filter)").into()
                    } else {
                        tr(app.cfg.language, "Luz Nocturna desactivada", "Night Shift OFF").into()
                    },
                    [255, 168, 48],
                );
            }
            AppAction::ToggleTempUnit => {
                app.cfg.use_fahrenheit = !app.cfg.use_fahrenheit;
                app.cfg.save();
                app.widgets.mark_dirty(WidgetKind::Weather);
                app.island.mark_dirty();
                app.island.show_toast(
                    if app.cfg.use_fahrenheit {
                        tr(app.cfg.language, "Temperatura en Fahrenheit (°F)", "Temperature in Fahrenheit (°F)").into()
                    } else {
                        tr(app.cfg.language, "Temperatura en Celsius (°C)", "Temperature in Celsius (°C)").into()
                    },
                    [56, 189, 248],
                );
            }
            AppAction::ApplyNightShiftStrength => {
                if app.cfg.night_shift_enabled {
                    gamma_filter::apply_night_shift(true, app.cfg.night_shift_strength);
                }
                app.control_center.dirty = true;
                app.settings.dirty = true;
                app.menu_bar.mark_dirty();
                app.widgets.mark_dirty(WidgetKind::GamingHub);
            }
            AppAction::ToggleGameModeWinLock => {
                app.cfg.block_win_key_in_games = !app.cfg.block_win_key_in_games;
                app.cfg.save();
                ShellHooks::update_flags(
                    app.cfg.macos_start_menu,
                    app.cfg.block_win_key_in_games,
                    app.cfg.custom_desktop_menu,
                    app.cfg.macos_alt_tab,
                    app.is_true_fullscreen,
                );
                app.widgets.mark_dirty(WidgetKind::GamingHub);
                app.control_center.dirty = true;
                app.menu_bar.mark_dirty();
                app.settings.dirty = true;
                app.osd_hud.trigger(
                    OsdKind::GameMode(app.cfg.block_win_key_in_games),
                    &app.cfg,
                    app.is_true_fullscreen,
                );
                app.island.show_toast(
                    if app.cfg.block_win_key_in_games {
                        tr(app.cfg.language, "Modo Juego ON (Win bloqueada)", "Game Mode ON (Win Locked)").into()
                    } else {
                        tr(app.cfg.language, "Modo Juego desactivado", "Game Mode OFF").into()
                    },
                    if app.cfg.block_win_key_in_games { [48, 209, 88] } else { [142, 152, 174] },
                );
            }
            AppAction::ExecuteSiriText(cmd) => {
                execute_siri_command(app, &cmd);
            }
            AppAction::RecordLaunchpadRecent(name) => {
                app.cfg
                    .recent_launchpad_apps
                    .retain(|x| !x.eq_ignore_ascii_case(&name));
                app.cfg.recent_launchpad_apps.insert(0, name);
                app.cfg.recent_launchpad_apps.truncate(12);
                app.cfg.save();
            }
            AppAction::ApplyQuickProfile(pid) => {
                match pid {
                    0 => {
                        // Gaming 0% Impacto
                        app.cfg.block_win_key_in_games = true;
                        app.cfg.dock_auto_hide_fullscreen = true;
                        app.cfg.dock_dodge_windows = true;
                        app.cfg.show_widgets = false;
                        app.cfg.show_menu_bar = false;
                        app.cfg.show_osd_hud = false;
                        app.cfg.alttab_live_previews = true;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil Gaming 0% aplicado", "Gaming 0% profile applied").into(),
                            [48, 209, 88],
                        );
                    }
                    1 => {
                        // macOS 26 Completo
                        app.cfg.hide_taskbar = true;
                        app.cfg.hide_desktop_icons = false;
                        app.cfg.macos_desktop_icons = true;
                        app.cfg.show_dock = true;
                        app.cfg.dock_always_auto_hide = false;
                        app.cfg.dock_hover_previews = true;
                        app.cfg.show_island = true;
                        app.cfg.show_menu_bar = true;
                        app.cfg.show_osd_hud = true;
                        app.cfg.show_widgets = true;
                        app.cfg.macos_start_menu = true;
                        app.cfg.macos_alt_tab = true;
                        app.cfg.alttab_live_previews = true;
                        app.cfg.custom_desktop_menu = true;
                        app.cfg.show_tray_capsule = false;
                        app.cfg.iphone_lock_screen = true;
                        app.cfg.lock_clock_style = LockClockStyle::LiquidGlass;
                        app.cfg.dock_material = DockMaterial::LiquidGlass;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil ❖ macOS 27 Studio aplicado", "❖ macOS 27 Studio profile applied").into(),
                            app.cfg.accent_rgb(),
                        );
                    }
                    _ => {
                        // Minimal Zen
                        app.cfg.hide_taskbar = true;
                        app.cfg.hide_desktop_icons = true;
                        app.cfg.show_widgets = false;
                        app.cfg.show_dock = true;
                        app.cfg.dock_always_auto_hide = true;
                        app.cfg.show_island = true;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil ◌ Minimal Zen aplicado", "◌ Minimal Zen profile applied").into(),
                            [162, 118, 255],
                        );
                    }
                }
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.dock.set_visible(app.cfg.show_dock);
                app.island.set_visible(app.cfg.show_island);
                app.pending_actions.push(AppAction::ApplyConfigChanges);
            }
            AppAction::StartColorPicker => {
                app.color_picker.start();
            }
            AppAction::ToggleKeepAwake => {
                app.keep_awake = !app.keep_awake;
                set_keep_awake(app.keep_awake);
                app.island.keep_awake = app.keep_awake;
                app.island.show_toast(
                    if app.keep_awake {
                        tr(app.cfg.language, "Modo Café: PC siempre despierto", "Caffeine: Keep PC Awake ON").into()
                    } else {
                        tr(app.cfg.language, "Modo Café desactivado", "Caffeine: Keep Awake OFF").into()
                    },
                    if app.keep_awake { [255, 159, 10] } else { [142, 152, 174] },
                );
            }
            AppAction::SnapWindow(mode) => {
                if let Some(target_rc) = snap_foreground_window(app.own_pid, mode) {
                    let msg = snap_mode_label(app.cfg.language, mode);
                    app.snap_ghost.flash(&mut app.gfx, target_rc, app.cfg.accent_rgb(), msg);
                    app.island.show_toast(msg.into(), app.cfg.accent_rgb());
                }
            }
            AppAction::MoveWindowToMonitor(delta) => {
                if let Some((dst_rc, mon_num)) =
                    move_foreground_window_to_adjacent_monitor(app.own_pid, delta)
                {
                    let msg = format!(
                        "{} {}",
                        tr(app.cfg.language, "Monitor", "Display"),
                        mon_num
                    );
                    app.snap_ghost
                        .flash(&mut app.gfx, dst_rc, app.cfg.accent_rgb(), &msg);
                    app.island.show_toast(msg, app.cfg.accent_rgb());
                }
            }
            AppAction::OpenIslandTab(tab_idx) => {
                app.power_dialog.close();
                app.spotlight.close();
                app.control_center.close();
                app.island.active_tab = match tab_idx {
                    0 => island::IslandTab::Media,
                    1 => island::IslandTab::Mixer,
                    2 => island::IslandTab::Timer,
                    3 => island::IslandTab::Weather,
                    4 => island::IslandTab::Shelf,
                    _ => island::IslandTab::System,
                };
                app.island.expanded = true;
                app.island.mark_dirty();
            }
            AppAction::ToggleMicMute => {
                app.media_svc.send(AudioCommand::ToggleMicMute);
            }
            AppAction::ToggleDownloadsStack(anchor_x) => {
                let top_px = app.dock.dock_zone_top_px(&app.cfg);
                app.downloads_stack.toggle_at(anchor_x, top_px);
            }
            AppAction::ToggleTaskbar => {
                app.cfg.hide_taskbar = !app.cfg.hide_taskbar;
                app.cfg.save();
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(
                        app.cfg.reclaim_work_area,
                        app.menu_bar.reserved_top_px(&app.cfg),
                        app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                        app.own_pid,
                    );
                    app.island.show_toast(
                        tr(app.cfg.language, "Barra de Windows oculta", "Windows Taskbar hidden").into(),
                        [56, 189, 248],
                    );
                } else {
                    restore_windows_taskbar();
                    if app.cfg.show_menu_bar {
                        app.menu_bar.sync_config(&app.cfg);
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                        let _ = apply_all_monitors_work_area(
                            false,
                            app.menu_bar.reserved_top_px(&app.cfg),
                            app.cfg.menu_bar_all_monitors,
                            app.own_pid,
                            false,
                        );
                    }
                    app.island.show_toast(
                        tr(app.cfg.language, "Barra de Windows visible", "Windows Taskbar restored").into(),
                        [48, 209, 88],
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ToggleDesktopIcons => {
                app.cfg.hide_desktop_icons = !app.cfg.hide_desktop_icons;
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    if app.cfg.hide_desktop_icons {
                        tr(app.cfg.language, "Iconos ocultos", "Desktop icons hidden").into()
                    } else {
                        tr(app.cfg.language, "Iconos visibles", "Desktop icons visible").into()
                    },
                    [175, 82, 222],
                );
                app.settings.dirty = true;
            }
            AppAction::ToggleMacDesktopIcons => {
                app.cfg.macos_desktop_icons = !app.cfg.macos_desktop_icons;
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    if app.cfg.macos_desktop_icons {
                        tr(app.cfg.language, "Iconos de escritorio macOS activados", "macOS Desktop Icons enabled").into()
                    } else {
                        tr(app.cfg.language, "Iconos nativos de Windows restaurados", "Native Windows Icons restored").into()
                    },
                    app.cfg.accent_rgb(),
                );
                app.settings.dirty = true;
            }
            AppAction::SyncDesktopIcons => {
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
            }
            AppAction::ArrangeDesktopIcons => {
                app.desktop_icons.auto_arrange(&mut app.cfg);
                app.island.show_toast(
                    tr(app.cfg.language, "Iconos ordenados (estilo macOS)", "Icons arranged (macOS)").into(),
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::SetDesktopIconScale(scale) => {
                app.cfg.desktop_icon_scale = scale.clamp(0.80, 1.25);
                app.cfg.save();
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    format!(
                        "{}: {:.0}%",
                        tr(app.cfg.language, "Tamaño de iconos", "Icon size"),
                        app.cfg.desktop_icon_scale * 100.0
                    ),
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::OpenQuickLook(path) => {
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.spotlight.close();
                app.quick_look.toggle_path(&path);
            }
            AppAction::PinDesktopAppToDock { name, target_path, args } => {
                app.cfg
                    .hidden_pin_paths
                    .retain(|p| !p.eq_ignore_ascii_case(&target_path));
                if !app
                    .cfg
                    .custom_pins
                    .iter()
                    .any(|p| p.target_path.eq_ignore_ascii_case(&target_path))
                {
                    app.cfg.custom_pins.push(CustomPin {
                        name: name.clone(),
                        target_path,
                        args,
                    });
                    app.cfg.save();
                    app.dock.clear_icon_cache();
                    app.dock.refresh_apps(&app.gfx, &app.cfg);
                    app.island.show_toast(
                        format!("{}: {}", tr(app.cfg.language, "Anclado al Dock", "Pinned to Dock"), name),
                        [48, 209, 88],
                    );
                }
            }
            AppAction::ToggleWidgets => {
                app.cfg.show_widgets = !app.cfg.show_widgets;
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.island.show_toast(
                    if app.cfg.show_widgets {
                        tr(app.cfg.language, "Widgets activados", "Widgets enabled").into()
                    } else {
                        tr(app.cfg.language, "Widgets ocultos", "Widgets hidden").into()
                    },
                    [48, 209, 88],
                );
                app.settings.dirty = true;
            }
            AppAction::ToggleIsland => {
                app.cfg.show_island = !app.cfg.show_island;
                app.cfg.save();
                app.island.set_visible(app.cfg.show_island);
                app.settings.dirty = true;
            }
            AppAction::ToggleExpandIsland => {
                app.power_dialog.close();
                app.spotlight.close();
                app.control_center.close();
                app.island.toggle_expanded();
            }
            AppAction::ToggleMacosCursor => {
                app.cfg.macos_cursor = !app.cfg.macos_cursor;
                app.cfg.save();
                if app.cfg.macos_cursor {
                    macos_cursor::apply_macos_cursors(app.cfg.cursor_scale);
                    app.island.show_toast(
                        tr(app.cfg.language, "Cursor macOS activado (0% CPU)", "macOS Cursor enabled (0% CPU)").into(),
                        [48, 209, 88],
                    );
                } else {
                    macos_cursor::restore_windows_cursors();
                    app.island.show_toast(
                        tr(app.cfg.language, "Cursor de Windows restaurado", "Windows cursor restored").into(),
                        [142, 142, 147],
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ApplyMacosCursorScale => {
                if app.cfg.macos_cursor {
                    macos_cursor::apply_macos_cursors(app.cfg.cursor_scale);
                    app.island.show_toast(
                        format!(
                            "{}: {:.0}%",
                            tr(app.cfg.language, "Tamaño cursor", "Cursor size"),
                            app.cfg.cursor_scale * 100.0
                        ),
                        app.cfg.accent_rgb(),
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ToggleDock => {
                app.cfg.show_dock = !app.cfg.show_dock;
                app.cfg.save();
                app.dock.set_visible(app.cfg.show_dock);
                app.settings.dirty = true;
            }
            AppAction::RefreshDockIcons => {
                app.dock.clear_icon_cache();
                app.dock.refresh_apps(&app.gfx, &app.cfg);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
            }
            AppAction::RefreshNetData => {
                app.last_net_refresh = Instant::now();
                spawn_net_fetch(
                    app.host_hwnd,
                    Arc::clone(&app.net),
                    app.cfg.weather_city.clone(),
                    app.cfg.stock_tickers.clone(),
                    app.cfg.language,
                );
            }
            AppAction::SyncWidgetsVisibility => {
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.widgets.mark_all_dirty();
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::PreviewDockLayout => {
                app.dock.preview_layout(&app.cfg);
            }
            AppAction::PreviewIslandLayout => {
                app.island.reposition(&app.cfg);
                app.island.mark_dirty();
            }
            AppAction::ApplyConfigChanges => {
                app.menu_bar.sync_config(&app.cfg);
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(
                        app.cfg.reclaim_work_area,
                        app.menu_bar.reserved_top_px(&app.cfg),
                        app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                        app.own_pid,
                    );
                } else {
                    restore_windows_taskbar();
                    if app.cfg.show_menu_bar {
                        app.menu_bar.sync_config(&app.cfg);
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                        let _ = apply_all_monitors_work_area(
                            false,
                            app.menu_bar.reserved_top_px(&app.cfg),
                            app.cfg.menu_bar_all_monitors,
                            app.own_pid,
                            false,
                        );
                    }
                }
                app.island.reposition(&app.cfg);
                app.island.mark_dirty();
                set_start_with_windows(app.cfg.start_with_windows);
                app.dock.sync_layout(&app.cfg);
                app.dock.refresh_apps(&app.gfx, &app.cfg);
                app.widgets.mark_all_dirty();
                app.settings.dirty = true;
                app.tray_capsule.sync_config(&app.cfg);
                ShellHooks::update_flags(
                    app.cfg.macos_start_menu,
                    app.cfg.block_win_key_in_games,
                    app.cfg.custom_desktop_menu,
                    app.cfg.macos_alt_tab,
                    app.is_true_fullscreen,
                );
                app.siri.sync_config(
                    app.cfg.siri_enabled,
                    app.cfg.siri_wake_word,
                    app.cfg.siri_sensitivity,
                    app.cfg.siri_voice_reply,
                    app.cfg.language,
                );
            }
            AppAction::ApplyWallpaperPreset(idx) => {
                if !apply_preset_wallpaper_async(idx, app.host_hwnd.0 as isize) {
                    app.island.show_toast(
                        tr(app.cfg.language, "No se encontró el fondo", "Wallpaper not found").into(),
                        [255, 105, 97],
                    );
                }
            }
            AppAction::ImportCustomWallpaper => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Imágenes (*.png;*.jpg;*.jpeg;*.bmp)|*.png;*.jpg;*.jpeg;*.bmp",
                    tr(app.cfg.language, "Seleccionar fondo de pantalla", "Select wallpaper"),
                ) {
                    if apply_wallpaper_file(&path) {
                        app.cfg.custom_wallpaper_path = path;
                        app.cfg.save();
                        app.settings.dirty = true;
                    }
                }
            }
            AppAction::PickPhotoWidgetImage => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Imágenes (*.png;*.jpg;*.jpeg;*.bmp)|*.png;*.jpg;*.jpeg;*.bmp",
                    tr(app.cfg.language, "Seleccionar foto para widget", "Select photo for widget"),
                ) {
                    app.cfg.photo_path = path;
                    app.cfg.save();
                    app.widgets.mark_dirty(WidgetKind::Photos);
                }
            }
            AppAction::StartQuickTimer(mins) => {
                app.timer.start_minutes(mins);
                app.widgets.mark_dirty(WidgetKind::Timer);
                app.island.show_toast(format!("Timer: {} min", mins), [255, 159, 10]);
            }
            AppAction::OpenWidgetEditor(_kind) => {
                app.settings.open(&app.cfg, Some(SettingsTab::Widgets));
            }
            AppAction::ApplyWidgetLayoutPreset(pid) => {
                app.cfg.show_widgets = true;
                for &k in WidgetKind::all() {
                    app.cfg.widget_placement_mut(k).enabled = false;
                }
                let specs: &[(WidgetKind, WidgetSize, i32, i32)] = match pid {
                    // 0: Minimal clean top-left iPhone cluster (S + M)
                    0 => &[
                        (WidgetKind::Weather, WidgetSize::Small, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Medium, 212, 24),
                    ],
                    // 1: Productivity Studio (Weather M + Calendar M + Notes S + Timer S + Reminders M)
                    1 => &[
                        (WidgetKind::Weather, WidgetSize::Medium, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Medium, 24, 212),
                        (WidgetKind::Reminders, WidgetSize::Medium, 24, 400),
                        (WidgetKind::Notes, WidgetSize::Small, 400, 24),
                        (WidgetKind::Timer, WidgetSize::Small, 400, 212),
                    ],
                    // 2: Full Dashboard Pro with Large iOS 18 hero widgets!
                    2 => &[
                        (WidgetKind::Weather, WidgetSize::Large, 24, 24),
                        (WidgetKind::Stocks, WidgetSize::Medium, 24, 400),
                        (WidgetKind::Calendar, WidgetSize::Large, 400, 24),
                        (WidgetKind::SystemMonitor, WidgetSize::Medium, 400, 400),
                    ],
                    // 3: Music & PC Studio (Apple Music M + SystemMonitor M + Weather S + Calendar S)
                    3 => &[
                        (WidgetKind::Weather, WidgetSize::Small, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Small, 212, 24),
                        (WidgetKind::NowPlaying, WidgetSize::Medium, 24, 212),
                        (WidgetKind::SystemMonitor, WidgetSize::Medium, 24, 400),
                    ],
                    // 4: Gaming Esports Hub (GamingHub M + NowPlaying M + Weather S + Timer S)
                    _ => &[
                        (WidgetKind::GamingHub, WidgetSize::Medium, 24, 24),
                        (WidgetKind::NowPlaying, WidgetSize::Medium, 24, 212),
                        (WidgetKind::Weather, WidgetSize::Small, 24, 400),
                        (WidgetKind::Timer, WidgetSize::Small, 212, 400),
                    ],
                };
                for &(k, sz, x, y) in specs {
                    let p = app.cfg.widget_placement_mut(k);
                    p.enabled = true;
                    p.size = sz;
                    p.x = x;
                    p.y = y;
                }
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::ResetWidgetPositions => {
                let defaults = default_widget_placements();
                for d in defaults {
                    let p = app.cfg.widget_placement_mut(d.kind);
                    p.x = d.x;
                    p.y = d.y;
                    p.size = d.size;
                }
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::ShowIslandToast(msg, rgb) => {
                app.island.show_toast(msg, rgb);
            }
            AppAction::MediaCommand(code) => match code {
                0 => app.media_svc.send(AudioCommand::MediaPlayPause),
                1 => app.media_svc.send(AudioCommand::MediaNext),
                2 => app.media_svc.send(AudioCommand::MediaPrev),
                3 => app.media_svc.send(AudioCommand::ToggleMasterMute),
                4 => app.media_svc.send(AudioCommand::MediaNextSession),
                _ => {}
            },
            AppAction::SetMasterVolumePct(pct) => {
                let v = (pct.min(100) as f32) / 100.0;
                app.media_svc.send(AudioCommand::SetMasterVolume(v));
                app.island.show_toast(format!("Volumen: {}%", pct.min(100)), app.cfg.accent_rgb());
            }
            AppAction::LockPc => {
                app.power_dialog.close();
                app.control_center.close();
                app.spotlight.close();
                app.launchpad.close();
                app.mission_control.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                // Always launch Aether's custom Multi-Monitor iPhone Liquid Glass Lock Screen!
                app.lock_screen.lock(&app.gfx, &app.cfg);
            }
            AppAction::TriggerSiri => {
                app.siri.trigger_listen(app.cfg.language);
                app.island.mark_dirty();
            }
            AppAction::CancelSiri => {
                app.siri.cancel();
                app.island.mark_dirty();
            }
            AppAction::SyncSiriConfig => {
                app.siri.sync_config(
                    app.cfg.siri_enabled,
                    app.cfg.siri_wake_word,
                    app.cfg.siri_sensitivity,
                    app.cfg.siri_voice_reply,
                    app.cfg.language,
                );
                app.island.mark_dirty();
            }
            AppAction::Screenshot => launch_snipping_tool(),
            AppAction::CaptureStudioScreenshot => {
                app.control_center.close();
                app.spotlight.close();
                app.launchpad.close();
                run_desktop_work(app.host_hwnd, || WorkResult::Screenshot(capture_primary_screen_png_and_clipboard()));
            }
            AppAction::OpenTrash => open_recycle_bin(),
            AppAction::EmptyTrash => {
                if crate::shell::confirm_empty_recycle_bin(app.host_hwnd, matches!(app.cfg.language, config::Language::Es)) {
                    let hwnd = app.host_hwnd.0 as isize;
                    run_desktop_work(app.host_hwnd, move || WorkResult::Trash(empty_recycle_bin(HWND(hwnd as *mut _))));
                }
            }
            AppAction::ExportConfig => {
                if let Some(path) = save_file_dialog(
                    app.settings.hwnd,
                    "Aether Config (*.json)|*.json",
                    tr(app.cfg.language, "Exportar ajustes de Aether", "Export Aether settings"),
                    "aether-backup.json",
                ) {
                    if let Ok(json) = serde_json::to_string_pretty(&app.cfg) {
                        if std::fs::write(&path, json).is_ok() {
                            app.island.show_toast(
                                tr(app.cfg.language, "Ajustes exportados", "Settings exported").into(),
                                [48, 209, 88],
                            );
                        }
                    }
                }
            }
            AppAction::ImportConfig => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Aether Config (*.json)|*.json",
                    tr(app.cfg.language, "Importar ajustes de Aether", "Import Aether settings"),
                ) {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        if let Ok(loaded) = serde_json::from_str::<AppConfig>(&raw) {
                            app.cfg = loaded;
                            app.cfg.save();
                            let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                            set_desktop_icons_visible(show_win_icons);
                            app.widgets.sync_with_config(&app.gfx, &app.cfg);
                            app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                            app.dock.clear_icon_cache();
                            app.dock.sync_layout(&app.cfg);
                            app.dock.refresh_apps(&app.gfx, &app.cfg);
                            app.island.reposition(&app.cfg);
                            app.island.mark_dirty();
                            app.menu_bar.sync_config(&app.cfg);
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                            if app.cfg.hide_taskbar {
                                hide_windows_taskbar(
                                    app.cfg.reclaim_work_area,
                                    app.menu_bar.reserved_top_px(&app.cfg),
                                    app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                                    app.own_pid,
                                );
                            } else {
                                restore_windows_taskbar();
                                if app.cfg.show_menu_bar {
                                    app.menu_bar.sync_config(&app.cfg);
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                                    let _ = apply_all_monitors_work_area(
                                        false,
                                        app.menu_bar.reserved_top_px(&app.cfg),
                                        app.cfg.menu_bar_all_monitors,
                                        app.own_pid,
                                        false,
                                    );
                                }
                            }
                            app.tray_capsule.sync_config(&app.cfg);
                            app.tray_capsule.mark_dirty();
                            app.settings.dirty = true;
                            app.island.show_toast(
                                tr(app.cfg.language, "Ajustes importados", "Settings imported").into(),
                                [10, 132, 255],
                            );
                        }
                    }
                }
            }
            AppAction::CopyDiagnostics => {
                let mon = get_primary_monitor_rect();
                let (ram_mb, cpu_pct, gpu_str) = app
                    .media_svc
                    .state
                    .lock()
                    .map(|s| {
                        let g = crate::media_audio::format_gpu_badge(
                            s.telemetry.gpu_util_pct,
                            s.telemetry.gpu_temp_c,
                        )
                        .unwrap_or_else(|| "GPU N/A".to_string());
                        (s.telemetry.own_ram_mb, s.telemetry.own_cpu_pct, g)
                    })
                    .unwrap_or((0.0, 0.0, "GPU N/A".to_string()));
                let (slots, loaded) = app.dock.icon_counts();
                let engine_str = if app.gfx.has_gpu_compositor() && app.gfx.has_live_blur() {
                    "WinRT GPU (HostBackdropBrush)"
                } else if app.gfx.has_gpu_compositor() {
                    "WinRT GPU"
                } else {
                    "Legacy DIB"
                };
                let diag = format!(
                    "Aether Interface Pro v{} | {} {:.0}Hz | RAM: {:.2} MB | CPU: {:.2}% | {} | Display: {}x{} | Dock: {}/{} icons | Desktop Icons: {} | Active Widgets: {} | Taskbar Hidden: {} | Caffeine: {} | {}",
                    CURRENT_VERSION,
                    engine_str,
                    motion::refresh_hz(),
                    ram_mb,
                    cpu_pct,
                    gpu_str,
                    mon.right - mon.left,
                    mon.bottom - mon.top,
                    loaded,
                    slots,
                    app.desktop_icons.active_count(),
                    app.widgets.active_count(),
                    app.cfg.hide_taskbar,
                    app.keep_awake,
                    motion::perf_report(),
                );
                copy_text_to_clipboard(&diag);
                app.island.show_toast(
                    tr(app.cfg.language, "Diagnóstico copiado", "Diagnostics copied").into(),
                    [48, 209, 88],
                );
            }
            AppAction::ToggleReduceMotion => {
                app.cfg.reduce_motion = !app.cfg.reduce_motion;
                app.cfg.save();
                motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
                app.settings.dirty = true;
                app.island.show_toast(
                    if app.cfg.reduce_motion {
                        tr(app.cfg.language, "Reducir movimiento activado", "Reduce Motion ON").into()
                    } else {
                        tr(app.cfg.language, "Animaciones completas activadas", "Full animations ON").into()
                    },
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::ToggleGpuCompositor => {
                app.cfg.gpu_compositor = !app.cfg.gpu_compositor;
                app.cfg.save();
                app.settings.dirty = true;
                app.island.show_toast(
                    if app.cfg.gpu_compositor {
                        tr(app.cfg.language, "Motor GPU WinRT activado (reinicia para aplicar)", "WinRT GPU enabled (restart to apply)").into()
                    } else {
                        tr(app.cfg.language, "Modo clásico DIB seleccionado (reinicia para aplicar)", "Legacy DIB selected (restart to apply)").into()
                    },
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::TogglePerfHud => {
                app.perf_hud.toggle();
                app.island.show_toast(
                    if app.perf_hud.visible {
                        tr(app.cfg.language, "Perf HUD activado (Ctrl+Alt+Shift+F)", "Perf HUD ON (Ctrl+Alt+Shift+F)").into()
                    } else {
                        tr(app.cfg.language, "Perf HUD oculto", "Perf HUD hidden").into()
                    },
                    [56, 189, 248],
                );
            }
            AppAction::CheckForUpdates { silent } => {
                spawn_update_check(
                    app.host_hwnd,
                    WM_UPDATE_STATE,
                    Arc::clone(&app.updater),
                    app.cfg.update_feed_url.clone(),
                    app.cfg.language,
                    silent,
                );
            }
            AppAction::DownloadAndInstallUpdate => {
                let rel_opt = app.updater.lock().ok().and_then(|s| match &s.status {
                    UpdateStatus::Available(r) => Some(r.clone()),
                    _ => None,
                });
                if let Some(rel) = rel_opt {
                    spawn_download_and_install(
                        app.host_hwnd,
                        WM_UPDATE_STATE,
                        Arc::clone(&app.updater),
                        rel,
                        app.cfg.language,
                    );
                }
            }
            AppAction::QuitAndRestore => {
                app.menu_bar.unregister_appbar();
                app.media_svc.send(AudioCommand::Shutdown);
                restore_all_windows_ui();
                unsafe { PostQuitMessage(0); }
            }
        }
    }
}
