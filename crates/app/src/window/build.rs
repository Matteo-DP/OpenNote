//! Widgets, menus, shortcuts and actions of the main window.
use super::{
    lists::{list, row, scrolled},
    ribbon::worded,
    *,
};

impl Ui {
    pub(super) fn build(self: &Rc<Self>, app: &gtk::Application) {
        let ui = self;
        let ribbon = ui.build_ribbon();

        // Lists
        let tree = list(
            &ui.tree_sel,
            |o, a, _, _| {
                let r: TreeRow = row(Some(o.clone())).unwrap();
                a.set_margin_start(r.depth * 14);
                if r.node.kind == NodeKind::Section {
                    a.set_css_classes(&["section", &r.tint]);
                    if r.replaced {
                        a.add_css_class("replaced");
                    }
                    a.set_text(&r.node.name);
                } else {
                    a.set_css_classes(&["group"]);
                    a.set_text(&format!("{} {}", if r.open { "▾" } else { "▸" }, r.node.name));
                }
            },
            {
                let ui = Rc::downgrade(ui);
                move |o| {
                    let (Some(ui), Some(r)) = (ui.upgrade(), row::<TreeRow>(Some(o))) else { return gio::Menu::new() };
                    *ui.pointed.borrow_mut() = r.node.id.clone();
                    // What the menu makes goes where it was opened.
                    if r.node.kind == NodeKind::Section && *ui.section.borrow() != r.node.id {
                        ui.search.set_text("");
                        ui.open_section(&r.node.id);
                        glib::idle_add_local_once(move || ui.load_tree());
                    }
                    Ui::node_menu_of(&r.node)
                }
            },
        );
        let pages = list(
            &ui.pages_sel,
            |o, a, b, sign| {
                let r: PageRow = row(Some(o.clone())).unwrap();
                a.set_margin_start(r.level as i32 * 16);
                replaced::show_as(a, r.until);
                a.set_text(if r.title.is_empty() { "Untitled page" } else { &r.title });
                b.set_visible(!r.snippet.is_empty());
                b.set_text(&r.snippet);
                own::show_sign(sign, r.place);
            },
            {
                let ui = Rc::downgrade(ui);
                move |o| {
                    let (Some(ui), Some(r)) = (ui.upgrade(), row::<PageRow>(Some(o))) else { return gio::Menu::new() };
                    *ui.pointed.borrow_mut() = r.id.clone();
                    ui.page_menu(&r.id)
                }
            },
        );
        ui.tree_sel.connect_selected_item_notify(glib::clone!(
            #[weak]
            ui,
            move |s| {
                let Some(r) = row::<TreeRow>(s.selected_item()).filter(|_| !ui.quiet.get()) else { return };
                if r.node.kind == NodeKind::Section {
                    ui.search.set_text("");
                    ui.open_section(&r.node.id);
                } else {
                    let mut c = ui.collapsed.borrow_mut();
                    if !c.remove(&r.node.id) {
                        c.insert(r.node.id);
                    }
                    drop(c);
                    // Not from inside the list's own notification.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        ui,
                        move || ui.load_tree()
                    ));
                }
            }
        ));
        ui.pages_sel.connect_selected_item_notify(glib::clone!(
            #[weak]
            ui,
            move |s| {
                if let Some(r) = row::<PageRow>(s.selected_item()).filter(|_| !ui.quiet.get()) {
                    ui.open_page(&r.id);
                }
            }
        ));
        ui.search.connect_search_changed(glib::clone!(
            #[weak]
            ui,
            move |_| {
                ui.show_search();
                ui.search_now();
            }
        ));
        ui.search.set_search_delay(40);

        // Layout
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        left.add_css_class("sidebar");
        left.set_size_request(130, -1);
        left.append(&scrolled(&tree));
        let mid = gtk::Box::new(gtk::Orientation::Vertical, 0);
        mid.add_css_class("pages");
        mid.set_size_request(150, -1);
        mid.append(&scrolled(&pages));
        let add = |label: &str, tip: &str, action: &str| {
            let b = worded("plus", label, tip, action);
            b.set_valign(gtk::Align::Fill);
            b.add_css_class("add");
            b
        };
        let new = add("Section", "New section in this notebook", "win.make::here:section");
        ui.part("add-section", &new);
        ui.part("sections", &left);
        left.append(&new);
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let new = add("Page", "New page in this section (Ctrl+N)", "win.new");
        new.set_hexpand(true);
        ui.part("add-page", &new);
        foot.append(&new);
        let order = gio::Menu::new();
        for (by, label) in notes::SORTS {
            let i = gio::MenuItem::new(Some(label), None);
            i.set_action_and_target_value(Some("win.sort"), Some(&by.to_variant()));
            order.append_item(&i);
        }
        let sort = ribbon::drop_down(&crate::icons::icon("sort"), "Order of the pages", &order);
        sort.set_always_show_arrow(false);
        sort.add_css_class("add");
        ui.part("sort", &sort);
        foot.append(&sort);
        mid.append(&foot);
        ui.search.set_hexpand(true);
        let top = gtk::Box::builder().spacing(4).css_classes(["listbar"]).build();
        ui.books.set_size_request(120, -1);
        top.append(&ui.books);
        top.append(&ui.search);
        let scope = ui.scope_menu();
        top.append(&scope);
        ui.part("notebooks", &ui.books);
        ui.part("search", &ui.search);
        ui.part("scope", &scope);
        ui.part("pages", &mid);
        let desk = gtk::Overlay::builder().child(&ui.scroll).build();
        desk.add_overlay(ui.build_slides());
        desk.add_overlay(&ui.overview);
        desk.add_overlay(&ui.status);
        desk.add_overlay(ui.build_find());
        ui.status.connect_label_notify(glib::clone!(
            #[weak]
            ui,
            move |_| ui.show_status()
        ));
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&ui.notice);
        ui.past_text.set_hexpand(true);
        ui.past_bar.append(&ui.past_text);
        let back = gtk::Button::builder().label("Restore").action_name("win.restore").build();
        ui.past_bar.append(&back);
        right.append(&ui.past_bar);
        right.append(&desk);
        let columns = &ui.custom.columns;
        columns.set_start_child(Some(&left));
        columns.set_end_child(Some(&mid));
        columns.set_vexpand(true);
        columns.set_position(ui.size("sections"));
        columns.set_resize_start_child(false);
        columns.set_shrink_start_child(false);
        columns.set_shrink_end_child(false);
        let lists = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["lists"]).build();
        lists.append(&top);
        lists.append(columns);
        ui.drawer.set_vexpand(true);
        ui.drawer.fill(
            &lists,
            &right,
            glib::clone!(
                #[weak]
                ui,
                #[upgrade_or]
                false,
                move || {
                    let menu = ui.books.popover().is_some_and(|p| p.is_visible());
                    menu || ui.search.focus_child().is_some()
                }
            ),
            glib::clone!(
                #[weak]
                ui,
                #[upgrade_or]
                false,
                move || ui.is_writing()
            ),
        );
        for a in [ui.scroll.vadjustment(), ui.scroll.hadjustment()] {
            let near = glib::clone!(
                #[weak]
                ui,
                move |_: &gtk::Adjustment| ui.near_soon()
            );
            a.connect_value_changed(near.clone());
            a.connect_page_size_notify(near);
            a.connect_page_size_notify(glib::clone!(
                #[weak]
                ui,
                move |_| {
                    // Not during the layout that reported the new size.
                    glib::idle_add_local_once(move || ui.fit_slide());
                }
            ));
        }
        // What held the lists open may let go while the pointer is elsewhere.
        let release = glib::clone!(
            #[weak(rename_to = d)]
            ui.drawer,
            move || {
                glib::idle_add_local_once(move || d.release());
            }
        );
        let focus = gtk::EventControllerFocus::new();
        let r = release.clone();
        focus.connect_leave(glib::clone!(
            #[weak]
            ui,
            move |_| {
                r();
                glib::idle_add_local_once(move || ui.show_search());
            }
        ));
        ui.search.add_controller(focus);
        ui.books.connect_active_notify(move |b| {
            if !b.is_active() {
                release();
            }
        });
        ui.search.connect_stop_search(glib::clone!(
            #[weak]
            ui,
            move |e| {
                e.set_text("");
                ui.scroll.child_focus(gtk::DirectionType::TabForward);
            }
        ));
        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.append(&ribbon);
        ui.custom.deck.set_child(Some(&ui.drawer));
        all.append(&ui.custom.deck);
        ui.win.set_child(Some(&all));

        // Actions
        let act = |name: &str, keys: &[&str], f: fn(&Rc<Ui>)| {
            let a = gio::SimpleAction::new(name, None);
            a.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |_, _| f(&ui)
            ));
            ui.win.add_action(&a);
            app.set_accels_for_action(&format!("win.{name}"), keys);
        };
        // The same, for actions with a parameter.
        let act_on = |name: &str, f: fn(&Rc<Ui>, &str)| {
            let a = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            a.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |_, v| f(&ui, v.and_then(|v| v.str()).unwrap_or_default())
            ));
            ui.win.add_action(&a);
        };
        ui.format_actions(|a, keys| app.set_accels_for_action(a, keys));
        act("untag", &[], |u| u.format(|o| o.remove_tags()));
        act("find-tags", &[], |u| {
            u.dock_lists(true);
            u.search.set_text("tag:");
        });
        act("mark", &["<Ctrl><Shift>h"], |u| u.last_colour("background-color", "#ffff00"));
        act("recolour", &[], |u| u.last_colour("color", "#e81224"));
        act("clear", &["<Ctrl>space"], |u| u.format(|o| o.clear_format()));
        act("grow", &["<Ctrl><Shift>greater", "<Ctrl><Shift>period"], |u| u.format(|o| o.resize_text(true)));
        act("shrink", &["<Ctrl><Shift>less", "<Ctrl><Shift>comma"], |u| u.format(|o| o.resize_text(false)));
        act("indent", &["<Alt><Shift>Right"], |u| u.indent(true));
        act("outdent", &["<Alt><Shift>Left"], |u| u.indent(false));
        act("undo", &["<Ctrl>z"], |u| u.step_history(true));
        act("redo", &["<Ctrl>y", "<Ctrl><Shift>z"], |u| u.step_history(false));
        act("zoom-in", &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"], |u| u.zoom_to(u.desk.level() * 1.25));
        act("zoom-out", &["<Ctrl>KP_Subtract", "<Ctrl>minus"], |u| u.zoom_to(u.desk.level() / 1.25));
        act("zoom-reset", &["<Ctrl>0"], |u| u.zoom_to(1.0));
        act("zoom-fit", &["<Ctrl><Alt>0"], |u| u.zoom_fit());
        let tool = gio::SimpleAction::new_stateful("tool", Some(glib::VariantTy::STRING), &"text".to_variant());
        tool.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, v| {
                let Some(name) = v.and_then(|v| v.get::<String>()) else { return };
                let again = a.state().and_then(|s| s.get::<String>()).as_ref() == Some(&name);
                match name.parse() {
                    Ok(i) if again => ui.pen_settings(i),
                    _ => ui.choose_tool(&name),
                }
            }
        ));
        ui.win.add_action(&tool);
        let touch = gio::SimpleAction::new_stateful("touch", None, &false.to_variant());
        touch.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, _| {
                ui.touch_draws.set(!ui.touch_draws.get());
                a.set_state(&ui.touch_draws.get().to_variant());
            }
        ));
        ui.win.add_action(&touch);
        let switch = |name: &str, on: fn(&Ui) -> &Cell<bool>| {
            let a = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            a.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |a, _| {
                    let now = !on(&ui).get();
                    on(&ui).set(now);
                    a.set_state(&now.to_variant());
                    // Both are about drawing, so take up a pen.
                    if now && !matches!(ui.tool.get(), Tool::Pen) {
                        ui.choose_tool(&ui.pen.get().to_string());
                    }
                }
            ));
            ui.win.add_action(&a);
        };
        switch("ruler", |u| &u.ruler);
        switch("neat", |u| &u.neat);
        act_on("ink", Ui::ink_action);
        ui.selection_keys();
        let add = gio::SimpleAction::new("add-pen", Some(glib::VariantTy::BOOLEAN));
        add.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| ui.add_pen(v.and_then(|v| v.get()).unwrap_or(false))
        ));
        ui.win.add_action(&add);
        act("draw", &["<Ctrl>d"], |u| {
            if u.tool.get() == Tool::Text {
                if !u.is_hidden("tab:Draw") {
                    u.tabs.set_visible_child_name("Draw");
                }
                u.choose_tool(&u.pen.get().to_string());
            } else {
                u.choose_tool("text");
            }
        });
        act("full-page", &["F11"], |u| u.toggle_full_page());
        let book = gio::SimpleAction::new_stateful("notebook", Some(glib::VariantTy::STRING), &"".to_variant());
        book.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| {
                if let Some(id) = v.and_then(|v| v.get::<String>()) {
                    ui.choose_notebook(&id);
                }
            }
        ));
        ui.win.add_action(&book);
        act_on("table", Ui::table_action);
        act_on("picture", Ui::picture_action);
        act("insert-picture", &[], |u| u.choose_files(true));
        act("attach", &[], |u| u.choose_files(false));
        act("remove-block", &[], |u| {
            let id = u.pointed.borrow().clone();
            u.edit_unit(&id, |_| false);
        });
        act("link", &["<Ctrl>k"], |u| u.link_dialog());
        act_on("link-do", Ui::link_action);
        act_on("symbol", |u, s| u.format(|o| o.type_text(s)));
        act_on("date", Ui::insert_date);
        app.set_accels_for_action("win.date::date", &["<Alt><Shift>d"]);
        app.set_accels_for_action("win.date::time", &["<Alt><Shift>t"]);
        app.set_accels_for_action("win.date::both", &["<Alt><Shift>f"]);
        act("video", &[], |u| u.video_dialog());
        let record = gio::SimpleAction::new_stateful("record", None, &false.to_variant());
        record.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, _| ui.toggle_recording()
        ));
        ui.win.add_action(&record);
        ui.accept_drops();
        act_on("insert-table", Ui::insert_table);
        act("ribbon", &["<Ctrl>F1"], |u| u.show_ribbon(!u.ribbon.reveals_child()));
        // Only the page changes; everything around it is always dark.
        let dark = gio::SimpleAction::new_stateful("dark-page", None, &(!paper::is_light()).to_variant());
        dark.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, _| {
                let light = ui.prefs.flip("light-paper");
                a.set_state(&(!light).to_variant());
                ui.set_light_paper(light);
            }
        ));
        ui.win.add_action(&dark);
        ui.set_light_paper(paper::is_light());
        act("nav", &["F9"], |u| {
            let docked = u.drawer.state() == Lists::Docked;
            // On a full page this is only for now.
            if u.full.get() { u.dock_lists(!docked) } else { u.switch("auto-lists", docked) }
        });
        act("find-page", &["<Ctrl>f"], |u| u.open_find(false));
        act("replace", &["<Ctrl>h"], |u| u.open_find(true));
        act("find-next", &["F3", "<Ctrl>g"], |u| u.find_step(true));
        act("find-previous", &["<Shift>F3", "<Ctrl><Shift>g"], |u| u.find_step(false));
        act("find-close", &[], |u| u.close_find());
        act("replace-one", &[], |u| u.replace_one());
        act("replace-all", &[], |u| u.replace_all());
        act("next-wrong", &["<Alt>F7"], |u| u.next_wrong());
        act_on("correct", Ui::correct);
        act_on("learn", |u, w| u.learn(w));
        act_on("page", Ui::page_action);
        act_on("open-page", |u, what| {
            if u.point_at_open_page() {
                u.page_action(what);
            }
        });
        act_on("move-page", Ui::move_to);
        act_on("copy-page", Ui::copy_to);
        act_on("tint", |u, n| u.set_tint(n));
        act_on("make", Ui::make_dialog);
        act_on("node", Ui::node_action);
        act("restore", &[], |u| {
            let id = u.open_id().unwrap_or_default();
            u.restore(&id);
        });
        act("commands", &["<Alt>q", "F1"], |u| u.commands_dialog());
        act("recent", &["<Ctrl><Shift>e"], |u| {
            u.dock_lists(true);
            u.search.set_text("recent:");
        });
        act("deleted", &[], |u| {
            u.dock_lists(true);
            u.search.set_text("deleted:");
        });
        let by = ui.prefs.get("sort").unwrap_or_default();
        let sort = gio::SimpleAction::new_stateful("sort", Some(glib::VariantTy::STRING), &by.to_variant());
        sort.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| ui.set_sort(v.and_then(|v| v.str()).unwrap_or_default())
        ));
        ui.win.add_action(&sort);
        for (name, f) in [
            ("lines", (|u: &Rc<Ui>, v: &str| u.set_look("lines", v)) as fn(&Rc<Ui>, &str)),
            ("paper", |u, v| u.set_look("paper", v)),
            ("all-lines", |u, v| u.set_default_lines(v)),
        ] {
            let a = gio::SimpleAction::new_stateful(name, Some(glib::VariantTy::STRING), &"".to_variant());
            a.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |_, v| f(&ui, v.and_then(|v| v.str()).unwrap_or_default())
            ));
            ui.win.add_action(&a);
        }
        if ui.opts.demo {
            act_on("import-notebook-file", |u, p| u.import_onenote(p.into(), false));
            // For looking at the result: `--demo --do sample-pdf::30`.
            act_on("sample-pdf", |u, n| {
                let file = u.dir.join("Glaciers.pdf");
                if std::fs::write(&file, demo::pdf(n.parse().unwrap_or(30))).is_ok() {
                    u.import_pdf(file);
                }
            });
        }
        if ui.opts.timing {
            act("measure-slides", &[], |u| u.measure_slides());
        }
        act_on("slide", Ui::slide_action);
        app.set_accels_for_action("win.slide::overview", &["<Ctrl><Alt>g"]);
        let slides = gio::SimpleAction::new_stateful("slides", None, &ui.slides_on().to_variant());
        slides.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, _| {
                let on = !ui.slides_on();
                a.set_state(&on.to_variant());
                ui.switch_slides(on);
            }
        ));
        ui.win.add_action(&slides);
        act("reader", &[], |u| drop(u.open_reader()));
        act("settings", &[], |u| u.settings_dialog());
        act_on("export", Ui::export_action);
        app.set_accels_for_action("win.export::print", &["<Ctrl>p"]);
        act_on("template", Ui::new_from_template);
        act("keep-template", &[], |u| u.keep_template());
        act_on("forget-template", |u, id| {
            let _ = u.store.borrow().forget_template(id);
            u.fill_templates();
        });
        act("words", &[], |u| u.count_words());
        act("paste-plain", &["<Ctrl><Shift>v"], |u| u.paste(true));
        act("paste", &[], |u| u.paste(false));
        act("cut", &[], |u| u.format(|o| o.view.emit_by_name::<()>("cut-clipboard", &[])));
        act("copy", &[], |u| u.format(|o| o.view.emit_by_name::<()>("copy-clipboard", &[])));
        act("line-up", &["<Alt><Shift>Up"], |u| u.move_paragraph(true));
        act("line-down", &["<Alt><Shift>Down"], |u| u.move_paragraph(false));
        act("previous-page", &["<Ctrl>Page_Up"], |u| u.step_page(-1));
        act("next-page", &["<Ctrl>Page_Down"], |u| u.step_page(1));
        let scope = gio::SimpleAction::new_stateful("scope", Some(glib::VariantTy::STRING), &"all".to_variant());
        scope.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| ui.set_scope(v.and_then(|v| v.str()).unwrap_or("all"))
        ));
        ui.win.add_action(&scope);
        let dict = ui.prefs.get("dictionary").unwrap_or_default();
        let dict = gio::SimpleAction::new_stateful("dictionary", Some(glib::VariantTy::STRING), &dict.to_variant());
        dict.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| ui.set_dictionary(v.and_then(|v| v.str()).unwrap_or_default())
        ));
        ui.win.add_action(&dict);
        ui.set_scope(&ui.prefs.get("search-in").unwrap_or_else(|| "all".into()));
        act("find", &["<Ctrl>e"], |u| {
            if u.drawer.state() == Lists::Hidden {
                u.drawer.show(Lists::Floating);
            }
            u.search.set_visible(true);
            u.search.grab_focus();
        });
        act("sync", &["F5"], |u| {
            u.save();
            u.send(Cmd::Refresh);
        });
        act("new", &["<Ctrl>n"], Ui::new_page);
        act("import", &["<Ctrl>o"], Ui::choose_pdf);
        act("import-notebook", &[], |u| u.choose_onenote(false));
        act("import-own", &[], |u| u.choose_onenote(true));
        act("server", &[], Ui::server_dialog);
        act("server-off", &[], Ui::confirm_disconnect);
        act("delete", &[], Ui::confirm_delete);
        act("backups", &[], Ui::backups_dialog);
        act("replaced", &[], Ui::replaced_dialog);
        act("connect", &[], Ui::connect_dialog);
        act("signout", &[], Ui::confirm_sign_out);
        act("close", &["<Ctrl>w", "<Ctrl>q"], |u| u.win.close());
        ui.start_custom();
    }
}
