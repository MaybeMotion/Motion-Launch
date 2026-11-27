//! System tray icon and its right-click menu (open, theme, reduce motion, quit).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{brand, window};

/// Things the tray menu asks the app to do.
#[derive(Clone, Debug)]
pub enum TrayCommand {
    SetTheme(String),
    ToggleReducedMotion,
    OpenThemesFolder,
}

pub struct Tray {
    icon: TrayIcon,
    open_item: MenuItem,
    theme_items: Vec<(String, CheckMenuItem)>,
    motion_item: CheckMenuItem,
    commands: Receiver<TrayCommand>,
}

impl Tray {
    /// `themes` is (id, display name) for every theme.
    pub fn create(
        ctx: &egui::Context,
        hotkey_label: &str,
        themes: &[(String, String)],
        current_theme: &str,
        reduced_motion: bool,
    ) -> Option<Self> {
        let open = MenuItem::new(format!("Open MotionLaunch\t{hotkey_label}"), true, None);
        let quit = MenuItem::new("Quit MotionLaunch", true, None);

        let theme_menu = Submenu::new("Theme", true);
        let mut theme_items = Vec::new();
        let mut actions: HashMap<MenuId, TrayCommand> = HashMap::new();
        for (id, name) in themes {
            let item = CheckMenuItem::new(name, true, id == current_theme, None);
            theme_menu.append(&item).ok()?;
            actions.insert(item.id().clone(), TrayCommand::SetTheme(id.clone()));
            theme_items.push((id.clone(), item));
        }
        let folder = MenuItem::new("Open themes folder…", true, None);
        theme_menu.append_items(&[&PredefinedMenuItem::separator(), &folder]).ok()?;
        actions.insert(folder.id().clone(), TrayCommand::OpenThemesFolder);

        let motion_item = CheckMenuItem::new("Reduce motion", true, reduced_motion, None);
        actions.insert(motion_item.id().clone(), TrayCommand::ToggleReducedMotion);
        let settings = MenuItem::new("Settings…", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &settings,
            &PredefinedMenuItem::separator(),
            &theme_menu,
            &motion_item,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .ok()?;

        let icon = Icon::from_rgba(brand::icon_rgba(32), 32, 32).ok()?;
        let tray_icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(format!("MotionLaunch ({hotkey_label})"))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let (tx, rx) = channel();
        let open_id = open.id().clone();
        let quit_id = quit.id().clone();
        let settings_id = settings.id().clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == open_id {
                window::show(&menu_ctx);
            } else if event.id == settings_id {
                crate::ipc::open_settings();
            } else if event.id == quit_id {
                std::process::exit(0);
            } else if let Some(cmd) = actions.get(&event.id) {
                let _ = tx.send(cmd.clone());
                menu_ctx.request_repaint();
            }
        })));

        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::show(&click_ctx);
            }
        }));

        Some(Self {
            icon: tray_icon,
            open_item: open,
            theme_items,
            motion_item,
            commands: rx,
        })
    }

    pub fn next_command(&self) -> Option<TrayCommand> {
        self.commands.try_recv().ok()
    }

    /// Ticks exactly one theme (the menu toggles items on click by itself).
    pub fn show_theme(&self, current: &str) {
        for (id, item) in &self.theme_items {
            item.set_checked(id == current);
        }
    }

    pub fn show_reduced_motion(&self, on: bool) {
        self.motion_item.set_checked(on);
    }

    /// After the shortcut changes in Settings.
    pub fn show_hotkey(&self, label: &str) {
        self.open_item.set_text(format!("Open MotionLaunch\t{label}"));
        let _ = self.icon.set_tooltip(Some(format!("MotionLaunch ({label})")));
    }
}
