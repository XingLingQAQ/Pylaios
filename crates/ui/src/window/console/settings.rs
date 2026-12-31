use super::*;
#[derive(Default)]
pub(super) struct Settings {
    pub checked: bool,
    pub update: Value,
    pub recording: bool,
    updating: Option<Instant>,
    section: usize,
    scroll: ScrollHandle,
}
const SECTIONS: [&str; 7] = [
    "系统接管",
    "外观",
    "选择器",
    "快捷键",
    "应用扫描",
    "记录与启动",
    "软件更新",
];
const MOTION_CHOICES: [(MotionMode, &str); 3] = [
    (MotionMode::On, "开启"),
    (MotionMode::Off, "关闭"),
    (MotionMode::System, "跟随系统"),
];
const MODS: [&str; 7] = [
    "",
    "Shift",
    "Ctrl",
    "Alt",
    "Ctrl+Shift",
    "Ctrl+Alt",
    "Alt+Shift",
];
fn section(i: usize, t: Palette) -> Div {
    col()
        .flex_none()
        .pt(px(if i == 0 { 20. } else { 32. }))
        .child(bold(SECTIONS[i], 16., t.ink).line_height(px(26.)))
}
fn setting(
    title: impl Into<SharedString>,
    hint: &'static str,
    control: impl IntoElement,
    t: Palette,
    line: bool,
) -> Div {
    row()
        .min_h(px(71.))
        .py(px(14.))
        .gap(px(16.))
        .when(line, |d| d.border_b_1().border_color(t.line))
        .child(
            col()
                .flex_1()
                .child(label(title, 14., t.ink).font_weight(FontWeight::MEDIUM))
                .when(!hint.is_empty(), |d| d.child(label(hint, 13., t.muted))),
        )
        .child(control)
}
fn miniature(dark: bool, split: bool) -> Div {
    let ink = if dark { 0xf1f1f3 } else { 0x17181b };
    let line = if dark { 0x36383f } else { 0xe5e5e9 };
    col()
        .flex_1()
        .h_full()
        .p(px(16.))
        .gap(px(8.))
        .when(!split, |d| d.rounded(px(10.)))
        .when(split && dark, |d| d.rounded_r(px(10.)))
        .when(split && !dark, |d| d.rounded_l(px(10.)))
        .bg(rgb(if dark { 0x131417 } else { 0xffffff }))
        .child(div().w(px(32.)).h(px(6.)).rounded_full().bg(rgb(ink)))
        .children(
            [1., 0.70, 0.85].map(|r| div().w(relative(r)).h(px(4.)).rounded_full().bg(rgb(line))),
        )
}
fn layout_preview(i: usize, t: Palette) -> Div {
    let dot = |i| {
        div()
            .size(px(22.))
            .rounded(px(5.))
            .bg(if i == 0 { t.ink } else { t.edge })
    };
    match i {
        0 => col()
            .gap(px(4.))
            .children((0..4).map(|i| dot(i).w(px(96.)).h(px(14.)).rounded(px(4.)))),
        1 => row()
            .w(px(100.))
            .gap(px(4.))
            .flex_wrap()
            .children((0..8).map(dot)),
        _ => center()
            .size(px(72.))
            .rounded_full()
            .bg(t.edge)
            .relative()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let origin = b.origin + point(px(36.), px(36.));
                        let p = |r: f32, a: f32| origin + point(px(a.sin() * r), px(-a.cos() * r));
                        let mut path = PathBuilder::fill();
                        path.move_to(origin);
                        for j in -10..=10 {
                            path.line_to(p(36., j as f32 * 0.03927));
                        }
                        path.close();
                        if let Ok(p) = path.build() {
                            w.paint_path(p, t.ink);
                        }
                        let mut path = PathBuilder::stroke(px(2.5));
                        for j in 0..8 {
                            path.move_to(origin);
                            path.line_to(p(37., (j as f32 + 0.5) * std::f32::consts::FRAC_PI_4));
                        }
                        if let Ok(p) = path.build() {
                            w.paint_path(p, t.paper);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(div().size(px(34.)).rounded_full().bg(t.paper)),
    }
}
impl Screen {
    pub(in crate::window) fn blur(&mut self, key: &str, cx: &mut Cx) {
        if self.view != View::Console || !self.busy.is_empty() {
            return;
        }
        match key {
            "history_days" => {
                let val = self.val(key).trim().parse::<u32>();
                if let Ok(n @ 0..=3650) = val {
                    if self.general()[key] != n {
                        self.call("general", json!({key:n}), cx);
                    }
                } else {
                    self.set(key, self.general()[key].to_string());
                    self.note("记录保留天数需在 0～3650 之间", cx);
                }
            }
            "active_profile" => {
                let val = self.val(key).trim();
                if val.is_empty() {
                    self.set(key, s(&self.general()[key]).to_owned());
                    self.note("场景名不能为空", cx);
                } else if self.general()[key] != val {
                    self.call("general", json!({key:val}), cx);
                }
            }
            _ if key.starts_with("depth:") => {
                if let Ok(i) = key[6..].parse::<usize>() {
                    let mut dirs = self.data["config"]["discovery"]["custom_dirs"].clone();
                    if i >= arr(&dirs).len() {
                        return;
                    }
                    let Ok(v @ 1..=8) = self.val(key).trim().parse::<usize>() else {
                        self.set(key, dirs[i]["max_depth"].to_string());
                        self.note("扫描层数需在 1～8 之间", cx);
                        return;
                    };
                    if dirs[i]["max_depth"] != v {
                        dirs[i]["max_depth"] = json!(v);
                        self.call("discovery", json!({"custom_dirs":dirs}), cx);
                    }
                }
            }
            _ => {}
        }
    }
    pub(super) fn record(&mut self, e: &KeyDownEvent, cx: &mut Cx) {
        let key = e.keystroke.key.as_str();
        if key == "escape" {
            self.console.settings.recording = false;
            return;
        }
        if matches!(key, "shift" | "control" | "alt" | "platform") {
            return;
        }
        let m = &e.keystroke.modifiers;
        let mut parts = vec![];
        for (on, name) in [
            (m.control, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
            (m.platform, "Super"),
        ] {
            if on {
                parts.push(name.to_string());
            }
        }
        parts.push(key.to_uppercase());
        self.console.settings.recording = false;
        self.call("general", json!({"hotkey":parts.join("+")}), cx);
    }
    pub(in crate::window) fn add_scan_dir(&mut self, path: &str, cx: &mut Cx) {
        let mut dirs = arr(&self.data["config"]["discovery"]["custom_dirs"]).to_vec();
        if dirs
            .iter()
            .any(|d| s(&d["path"]).eq_ignore_ascii_case(path))
        {
            return self.note("已添加这个目录", cx);
        }
        dirs.push(json!({"path":path,"max_depth":2}));
        self.call("discovery", json!({"custom_dirs":dirs}), cx);
    }
    pub(super) fn add_pattern(&mut self, cx: &mut Cx) {
        let Some(pattern) = opt(self.val("ignore")) else {
            return;
        };
        let mut patterns = text_list(&self.data["config"]["discovery"]["ignore_patterns"]);
        if !patterns.iter().any(|p| p == pattern) {
            patterns.push(pattern.into());
            self.call("discovery", json!({"ignore_patterns":patterns}), cx);
        }
    }
    fn switch(&self, method: &'static str, key: &'static str, cx: &Cx) -> Stateful<Div> {
        let state = match method {
            "integration" => &self.data["integration"],
            _ => &self.data["config"][method],
        };
        let on = if key == "memory_mode" {
            state[key] == "fast"
        } else {
            state[key] == true
        };
        click(key, cx, move |this, _, cx| {
            let next = if key == "memory_mode" {
                json!(if on { "low_mem" } else { "fast" })
            } else {
                json!(!on)
            };
            this.call(method, json!({key:next}), cx);
        })
        .child(self.fx.toggle((key, 0), self.theme, on))
    }
    fn visual_options(&self, theme: bool, cx: &Cx) -> Div {
        let t = self.theme;
        let (key, options) = if theme {
            (
                "theme",
                [
                    ("light", "白色", "默认"),
                    ("dark", "深色", "夜里不刺眼"),
                    ("system", "跟随系统", "随 Windows 切换"),
                ],
            )
        } else {
            (
                "picker_layout",
                [
                    ("list", "列表", "看得到完整路径"),
                    ("grid", "网格", "大图标，方向键移动"),
                    ("pie", "轮盘", "朝哪个方向滑就选哪个"),
                ],
            )
        };
        row()
            .gap(px(16.))
            .py(px(14.))
            .children(
                options
                    .into_iter()
                    .enumerate()
                    .map(|(i, (value, n, hint))| {
                        let selected = self.general()[key] == value;
                        click((key, i), cx, move |this, _, cx| {
                            this.call("general", json!({key:value}), cx)
                        })
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(
                            center()
                                .w_full()
                                .h(px(112.))
                                .rounded(px(12.))
                                .border_1()
                                .border_color(t.edge)
                                .overflow_hidden()
                                .when(selected, |d| d.border_2().border_color(t.ink))
                                .when(theme && i != 1, |d| d.child(miniature(false, i == 2)))
                                .when(theme && i != 0, |d| d.child(miniature(true, i == 2)))
                                .when(!theme, |d| d.child(layout_preview(i, t))),
                        )
                        .child(
                            label(n, 13., t.ink)
                                .mt(px(8.))
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(label(hint, 12., t.muted).max_w_full().truncate())
                    }),
            )
    }
    fn takeover(&self, cx: &Cx) -> Div {
        let t = self.theme;
        let data = &self.data["integration"];
        let mut view = section(0, t)
            .child(setting(
                "接管未关联文件的「打开方式」",
                "只对当前账户生效，不需要管理员权限，关闭后立即还原。",
                self.switch("integration", "open_with", cx),
                t,
                true,
            ))
            .when_some(data["open_with_error"].as_str(), |d, err| {
                d.child(label(err.to_owned(), 12., t.error))
            })
            .child(setting(
                "右键菜单「使用 Pylaios 打开」",
                "在文件、文件夹和目录空白处右键可见。",
                self.switch("integration", "context_menu", cx),
                t,
                true,
            ))
            .child(setting(
                "Windows 默认应用",
                "被系统锁定的后缀，需要在 Windows 设置里改一次。",
                button("defaults", t, false, cx, |this, _, cx| {
                    this.call("openDefaultApps", Value::Null, cx)
                })
                .child("打开系统设置")
                .child(icon("ArrowSquareOut", 14., t.sub)),
                t,
                true,
            ))
            .child(
                label("信任的项目目录", 14., t.ink)
                    .mt(px(14.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(label(
                "目录里的 .openwith.toml 会优先于全局规则。文件改动后需要重新信任。",
                13.,
                t.muted,
            ));
        for (i, v) in arr(&data["trusted_dirs"]).iter().enumerate() {
            let path = s(&v["path"]).to_owned();
            let valid = v["valid"] == true;
            view = view.child(
                row()
                    .gap(px(8.))
                    .child(label(path.clone(), 13., t.ink).flex_1().truncate())
                    .child(label(
                        if valid { "受信任" } else { "已变化" },
                        12.,
                        if valid { t.muted } else { t.warn },
                    ))
                    .child(tool(
                        ("revoke", i),
                        "X",
                        "撤销信任",
                        t,
                        cx,
                        move |this, _, cx| {
                            this.call("trust", json!({"path":path,"revoke":true}), cx)
                        },
                    )),
            );
        }
        view.child(
            row().mt(px(15.)).mb(px(14.)).child(
                button("trust", t, false, cx, |this, _, cx| {
                    this.choose("trust", false, cx)
                })
                .child(icon("FolderPlus", 14., t.ink))
                .child("信任目录"),
            ),
        )
    }
    fn key_settings(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let recording = self.console.settings.recording;
        let mut keys = section(3, t).child(setting(
            "唤起选择器",
            "抓取资源管理器里当前选中的文件。",
            button("record", t, false, cx, |this, w, cx| {
                this.focus.focus(w, cx);
                this.console.settings.recording = !this.console.settings.recording;
            })
            .w(px(192.))
            .when(recording, |d| d.border_color(t.gate))
            .child(if recording {
                "按下组合键，Esc 取消".to_owned()
            } else {
                s(&self.general()["hotkey"]).to_owned()
            }),
            t,
            true,
        ));
        for (k, other, n, hint) in [
            (
                "force_picker",
                "elevate_uac",
                "按住时总是弹出选择器",
                "临时跳过静默直开的规则。",
            ),
            ("elevate_uac", "force_picker", "按住时以管理员身份打开", ""),
        ] {
            let cfg = &self.data["config"]["modifiers"];
            let open = self.console.menu == k;
            let val = opt(s(&cfg[k])).unwrap_or("不启用").to_owned();
            keys = keys.child(setting(
                n,
                hint,
                button(k, t, false, cx, move |this, _, _| {
                    this.console.menu = if open { String::new() } else { k.into() }
                })
                .w(px(192.))
                .justify_between()
                .child(val)
                .child(icon("CaretDown", 14., t.muted)),
                t,
                true,
            ));
            if open {
                keys = keys.child(
                    row().gap(px(6.)).flex_wrap().children(
                        MODS.iter()
                            .filter(|&&v| v.is_empty() || cfg[other] != v)
                            .enumerate()
                            .map(|(i, &v)| {
                                button(("mod", i), t, cfg[k] == v, cx, move |this, _, cx| {
                                    this.console.menu.clear();
                                    this.call("modifiers", json!({k:v}), cx);
                                })
                                .child(if v.is_empty() {
                                    "不启用"
                                } else {
                                    v
                                })
                            }),
                    ),
                );
            }
        }
        if !self.values.contains_key("active_profile") {
            self.set(
                "active_profile",
                s(&self.general()["active_profile"]).to_owned(),
            );
        }
        keys.child(setting(
            "当前场景",
            "限定了场景的规则，只在对应场景下生效。",
            self.field("active_profile", "场景名", w, cx).w(px(152.)),
            t,
            false,
        ))
    }
    fn discovery_settings(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let mut scan = section(4, t);
        for (k, n, hint) in [
            ("scan_start_menu", "开始菜单", "当前用户与公共快捷方式"),
            ("scan_registry", "系统安装", "注册表 App Paths"),
            ("scan_scoop", "Scoop", "解析 shims 目录"),
            ("scan_path", "PATH 环境变量", "会带来较多命令行工具"),
        ] {
            scan = scan.child(setting(n, hint, self.switch("discovery", k, cx), t, true));
        }
        scan = scan.child(setting(
            "自定义扫描目录",
            "每个目录可单独设置扫描层数（1～8）。",
            button("add-dir", t, false, cx, |this, _, cx| {
                this.choose("scanDir", false, cx)
            })
            .child(icon("FolderPlus", 14., t.ink))
            .child("添加目录"),
            t,
            false,
        ));
        for (i, dir) in arr(&self.data["config"]["discovery"]["custom_dirs"])
            .to_vec()
            .into_iter()
            .enumerate()
        {
            let key = format!("depth:{i}");
            if !self.values.contains_key(&key) {
                self.set(&key, dir["max_depth"].to_string());
            }
            scan = scan.child(
                row()
                    .gap(px(8.))
                    .mb(px(6.))
                    .child(
                        label(s(&dir["path"]).to_owned(), 13., t.sub)
                            .flex_1()
                            .truncate(),
                    )
                    .child(self.field(&key, "1～8", w, cx).w(px(64.)))
                    .child(tool(
                        ("remove-scan", i),
                        "X",
                        "移除",
                        t,
                        cx,
                        move |this, _, cx| {
                            let mut dirs =
                                arr(&this.data["config"]["discovery"]["custom_dirs"]).to_vec();
                            dirs.remove(i);
                            this.call("discovery", json!({"custom_dirs":dirs}), cx);
                        },
                    )),
            );
        }
        let patterns = text_list(&self.data["config"]["discovery"]["ignore_patterns"]);
        scan.child(label("忽略的文件名", 14., t.ink))
            .child(label(
                "每次输入一条正则表达式，按回车添加。匹配的程序不会进入应用库。",
                13.,
                t.muted,
            ))
            .child(
                row()
                    .flex_wrap()
                    .p(px(4.))
                    .gap(px(4.))
                    .mt(px(10.))
                    .mb(px(14.))
                    .border_1()
                    .border_color(t.edge)
                    .rounded(px(8.))
                    .children(patterns.into_iter().enumerate().map(|(i, p)| {
                        click(("pattern", i), cx, move |this, _, cx| {
                            let mut all =
                                text_list(&this.data["config"]["discovery"]["ignore_patterns"]);
                            all.remove(i);
                            this.call("discovery", json!({"ignore_patterns":all}), cx);
                        })
                        .rounded(px(6.))
                        .h(px(24.))
                        .px(px(6.))
                        .gap(px(6.))
                        .bg(t.strong)
                        .child(label(p, 12., t.ink))
                        .child(icon("X", 12., t.muted))
                    }))
                    .child(div().flex_1().min_w(px(100.)).child(self.input(
                        "ignore",
                        "添加正则",
                        w,
                        cx,
                    ))),
            )
    }
    pub(super) fn update_dialog(&mut self, w: &Window, cx: &Cx) -> Div {
        let t = self.theme;
        let u = &self.console.settings.update;
        let installing = self.busy == "installUpdate";
        let pulse = if installing && !cx.reduce_motion() {
            let seconds = self
                .console
                .settings
                .updating
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f32();
            w.request_animation_frame();
            0.75 + 0.25 * (seconds * std::f32::consts::PI).cos()
        } else {
            self.console.settings.updating = None;
            1.
        };
        col()
            .w(px(480.))
            .p(px(20.))
            .gap(px(12.))
            .child(self.dialog_title(format!("更新至 {}", s(&u["version"])), cx))
            .children(
                text_list(&u["notes"])
                    .into_iter()
                    .map(|n| label(n, 13., t.sub)),
            )
            .when(installing, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(t.gate)
                        .opacity(pulse),
                )
            })
            .child(
                button("install-update", t, true, cx, |this, _, cx| {
                    this.call("installUpdate", Value::Null, cx)
                })
                .child(if self.busy == "installUpdate" {
                    "正在下载安装…"
                } else {
                    "安装并重新打开管理面板"
                }),
            )
    }
    pub(super) fn settings_view(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let handle = self.console.settings.scroll.clone();
        let section_idx = self.console.settings.section;
        let pos = self.fx.value(
            ("settings-nav", 0),
            section_idx as f32,
            section_idx as f32,
            SLIDE,
        );
        let nav = col()
            .w(px(128.))
            .flex_none()
            .pt(px(20.))
            .child(bold("设置", 22., t.ink).mb(px(14.)))
            .children(SECTIONS.iter().enumerate().map(|(i, &n)| {
                click(("jump", i), cx, move |this, _, _| {
                    this.console.settings.section = i;
                    this.console.settings.scroll.scroll_to_top_of_item(i);
                })
                .h(px(32.))
                .relative()
                .child(
                    label(n, 13., if section_idx == i { t.ink } else { t.muted })
                        .when(section_idx == i, |d| d.font_weight(FontWeight::SEMIBOLD)),
                )
                .when(section_idx == i, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(-12.))
                            .top(px(8. + (pos - i as f32) * 32.))
                            .w(px(2.))
                            .h(px(16.))
                            .bg(t.gate),
                    )
                })
            }));
        let picker = section(2, t)
            .child(self.visual_options(false, cx))
            .child(setting(
                "出现位置",
                "自动限制在屏幕工作区内。",
                self.fx.segment(
                    "pos",
                    &["屏幕居中", "鼠标附近"],
                    usize::from(self.general()["window_position"] == "cursor_near"),
                    t,
                    cx,
                    |this, i, cx| {
                        this.call(
                            "general",
                            json!({"window_position":(["screen_center","cursor_near"][i])}),
                            cx,
                        )
                    },
                ),
                t,
                true,
            ))
            .child(setting(
                "文件速览",
                "在选择器里显示文件类型、体积和开头几行。",
                self.switch("general", "enable_quick_preview", cx),
                t,
                true,
            ))
            .child(setting(
                "常驻预热",
                "下次启动托盘程序时生效。关闭后按需加载选择器，减少常驻内存占用。",
                self.switch("general", "memory_mode", cx),
                t,
                false,
            ));
        if !self.values.contains_key("history_days") {
            self.set("history_days", self.general()["history_days"].to_string());
        }
        let privacy = section(5, t)
            .child(setting(
                "无痕模式",
                "不再写入打开记录，也不参与推荐排序。",
                self.switch("general", "incognito", cx),
                t,
                true,
            ))
            .child(setting(
                "记录保留天数",
                "0 表示不自动清理。",
                self.field("history_days", "30", w, cx).w(px(80.)),
                t,
                true,
            ))
            .child(setting(
                "开机自动启动",
                "登录后在托盘常驻。",
                self.switch("general", "autostart", cx),
                t,
                false,
            ));
        let update = !self.console.settings.update.is_null();
        let status = if self.busy == "checkUpdate" {
            "正在检查…"
        } else if update {
            "有新版本可用"
        } else if self.console.settings.checked {
            "已经是最新版本"
        } else {
            "还没有检查"
        };
        let updates = section(6, t)
            .pb(px(96.))
            .child(setting(
                format!("当前版本 {}", s(&self.data["version"])),
                status,
                button("check", t, update, cx, move |this, _, cx| {
                    if update {
                        this.dialog("update")
                    } else {
                        this.call("checkUpdate", Value::Null, cx)
                    }
                })
                .child(if update {
                    "查看更新"
                } else {
                    "检查更新"
                }),
                t,
                true,
            ))
            .child(setting(
                "自动检查",
                "启动时在后台检查新版本。",
                self.switch("general", "auto_check_updates", cx),
                t,
                true,
            ))
            .child(setting(
                "自动安装",
                "校验 SHA-256 后安装，更新完成后重新打开管理面板。",
                self.switch("general", "auto_update", cx),
                t,
                false,
            ));
        let content = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .pr(px(10.))
            .id("settings")
            .track_scroll(&handle)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|this, _, w, cx| {
                w.on_next_frame({
                    let weak = cx.weak_entity();
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let h = &this.console.settings.scroll;
                            this.console.settings.section =
                                if h.offset().y.abs() + px(2.) >= h.max_offset().y {
                                    6
                                } else {
                                    h.top_item().min(6)
                                };
                            cx.notify();
                        });
                    }
                });
                let _ = this;
            }))
            .child(self.takeover(cx))
            .child(
                section(1, t)
                    .child(self.visual_options(true, cx))
                    .child(setting(
                        "界面动画",
                        "默认开启，只有「跟随系统」才使用 Windows 动画设置。",
                        self.fx.segment(
                            "motion-mode",
                            &MOTION_CHOICES.map(|(_, label)| label),
                            MOTION_CHOICES
                                .iter()
                                .position(|(mode, _)| *mode == self.motion_mode())
                                .unwrap_or(0),
                            t,
                            cx,
                            |this, i, cx| {
                                this.call("general", json!({"motion":MOTION_CHOICES[i].0}), cx)
                            },
                        ),
                        t,
                        false,
                    )),
            )
            .child(picker)
            .child(self.key_settings(w, cx))
            .child(self.discovery_settings(w, cx))
            .child(privacy)
            .child(updates);
        row()
            .size_full()
            .items_start()
            .justify_center()
            .px(px(24.))
            .child(
                row()
                    .items_start()
                    .size_full()
                    .max_w(px(858.))
                    .gap(px(48.))
                    .child(nav)
                    .child(
                        div()
                            .flex_1()
                            .relative()
                            .min_w_0()
                            .h_full()
                            .child(content.size_full()),
                    ),
            )
            .relative()
            .child(scrollbar(&handle, t).viewport_from_layout())
            .into_any_element()
    }
}
