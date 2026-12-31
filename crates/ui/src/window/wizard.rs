use super::*;
#[derive(Default)]
pub(super) struct Wizard {
    pub step: usize,

    visible: Option<usize>,
    pulse: Option<Instant>,
    pub options: Value,
    pub done: bool,
    pub error: String,
}
#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Ready,
    Working,
    Done,
    Failed,
}
impl Screen {
    pub(super) fn setup_view(&mut self, w: &Window, cx: &Cx) -> AnyElement {
        let t = self.theme;
        let setup = &self.data["setup"];
        let mode = s(&setup["mode"]);
        let uninstall = mode == "uninstall";
        let (action, lead, done, after, steps) = match mode {
            "uninstall" => (
                "卸载",
                "系统原来的打开方式会完整恢复。",
                "已经卸载",
                "打开方式、右键菜单和后缀关联都已还原。",
                [
                    "停止后台服务",
                    "还原打开方式、右键菜单与后缀关联",
                    "移除自启和快捷方式",
                    "清理程序目录",
                ],
            ),
            "upgrade" => (
                "更新",
                "规则、应用库和设置都会保留。",
                "更新完成",
                "规则和设置都保留着，可以继续使用。",
                [
                    "停止正在运行的服务",
                    "替换程序文件",
                    "重新配置系统集成",
                    "启动后台服务",
                ],
            ),
            _ => (
                "安装",
                "给每个文件找到合适的应用。",
                "安装完成",
                "双击文件，或按快捷键唤起选择器。",
                [
                    "复制程序文件",
                    "创建开始菜单快捷方式",
                    "配置打开方式、右键菜单与规则",
                    "启动后台服务",
                ],
            ),
        };
        let busy = self.busy == "setup";
        let finished = self.wizard.done;
        let step = self.wizard.step;
        let fraction = if finished {
            1.
        } else if busy {
            (step + 1) as f32 / 5.
        } else {
            0.
        };
        let open = match mode {
            "upgrade" => 0.3 + 0.7 * fraction,
            "uninstall" => 1. - fraction,
            _ => fraction,
        };
        let open = self.fx.value(("setup-door", 0), open, open, DOOR);
        let phase = if busy {
            Phase::Working
        } else if finished {
            Phase::Done
        } else if self.wizard.error.is_empty() {
            Phase::Ready
        } else {
            Phase::Failed
        };
        // The worker advances independently. If several steps complete during
        // the outgoing stage, enter only the newest phase, never replay stale work.
        let animate_first = self.wizard.visible.is_none() && popup::is_foreground(w);
        let (shown, fade) = self.fx.swap(
            "stage",
            &mut self.wizard.visible,
            phase as usize,
            0.18,
            animate_first,
        );
        let outgoing = shown != phase as usize;
        let offset = if outgoing { -6. } else { 8. } * (1. - fade);
        let busy = shown == Phase::Working as usize;
        let finished = shown == Phase::Done as usize;
        let pulse = if busy && !cx.reduce_motion() {
            let seconds = self
                .wizard
                .pulse
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f32();
            w.request_animation_frame();
            0.75 + 0.25 * (seconds * std::f32::consts::PI).cos()
        } else {
            self.wizard.pulse = None;
            1.
        };
        let check = |id: &'static str, txt: &'static str| {
            let on = self.wizard.options[id] == true;
            click(id, cx, move |this, _, _| {
                this.wizard.options[id] = json!(!on)
            })
            .gap(px(8.))
            .h(px(22.))
            .child(tick(t, on))
            .child(label(txt, 13., t.ink))
        };
        let mut body = col().mt(px(24.)).gap(px(12.)).items_start();
        if busy {
            for (i, name) in steps.iter().enumerate() {
                let done = self.fx.value(("check", i), f32::from(i < step), 0., SLIDE);
                let active = f32::from(i == step);
                let ink = self.fx.value(("step-ink", i), active, active, ease(0.3));
                let opacity = if i > step { 0.6 } else { 1. };
                body = body.child(
                    row()
                        .opacity(
                            self.fx
                                .value(("step-opacity", i), opacity, opacity, ease(0.3)),
                        )
                        .gap(px(12.))
                        .child(
                            center()
                                .size(px(16.))
                                .when(i < step, |d| {
                                    d.child(
                                        icon("Check", (14. * done).max(0.1), t.gate)
                                            .opacity(done.clamp(0., 1.)),
                                    )
                                })
                                .when(i >= step, |d| {
                                    d.child(
                                        div()
                                            .rounded_full()
                                            .size(px(if i == step { 8. } else { 6. }))
                                            .opacity(if i == step { pulse } else { 1. })
                                            .bg(if i == step { t.gate } else { t.edge }),
                                    )
                                }),
                        )
                        .child(
                            label(*name, 13., t.muted.blend(t.ink.opacity(ink)))
                                .when(i == step, |d| d.font_weight(FontWeight::MEDIUM)),
                        ),
                );
            }
        } else if !finished {
            if uninstall {
                body = body
                    .child(label(
                        "会停止后台服务，移除开机自启、快捷方式和程序目录。",
                        13.,
                        t.sub,
                    ))
                    .child(check("purge", "同时删除规则、设置和打开记录"))
                    .when(self.wizard.options["purge"] != true, |d| {
                        d.child(label("默认保留，重装后可以接着用。", 12., t.muted))
                    });
            } else {
                body = body
                    .child(
                        row()
                            .w_full()
                            .h(px(40.))
                            .bg(t.wash)
                            .pl(px(12.))
                            .pr(px(4.))
                            .gap(px(8.))
                            .rounded(px(8.))
                            .child(
                                label(s(&setup["dir"]).to_owned(), 13., t.ink)
                                    .flex_1()
                                    .truncate(),
                            )
                            .when(mode == "install", |d| {
                                d.child(tool(
                                    "dir",
                                    "FolderOpen",
                                    "更改安装目录",
                                    t,
                                    cx,
                                    |this, _, cx| this.choose("setup", false, cx),
                                ))
                            }),
                    )
                    .child(check("openWith", "接管系统「打开方式」与未知后缀"))
                    .child(check("menu", "添加资源管理器右键菜单"))
                    .child(check("autostart", "开机自动启动"));
            }
        }
        let mut version = format!("版本 {}", s(&self.data["version"]));
        if mode == "upgrade"
            && setup["existing"] != self.data["version"]
            && !setup["existing"].is_null()
        {
            version = format!("{} → {version}", s(&setup["existing"]));
        }
        if !finished && !busy && !uninstall {
            version.push_str(&format!("，约 {} MB", setup["size"]));
        }
        let footer = row()
            .gap(px(8.))
            .h(px(36.))
            .child(label(version, 12., t.muted))
            .child(space())
            .when(!busy && !finished, |d| {
                d.child(
                    button("cancel", t, false, cx, Self::close)
                        .h(px(36.))
                        .child("取消"),
                )
                .child(
                    button("start", t, true, cx, |this, _, cx| {
                        if !this.busy.is_empty() || this.wizard.done {
                            return;
                        }
                        let mut opts = this.wizard.options.clone();
                        opts["dir"] = this.data["setup"]["dir"].clone();
                        this.wizard.error.clear();
                        this.wizard.step = 0;
                        this.call("setup", opts, cx);
                    })
                    .px(px(24.))
                    .h(px(36.))
                    .when(uninstall, |d| d.bg(t.error).text_color(rgb(0xffffff)))
                    .child(if self.wizard.error.is_empty() {
                        action
                    } else {
                        "重试"
                    }),
                )
            })
            .when(finished, |d| {
                d.child(
                    button("finish", t, true, cx, move |this, w, cx| {
                        if uninstall {
                            this.close(w, cx)
                        } else {
                            this.call("openInstalled", Value::Null, cx)
                        }
                    })
                    .h(px(36.))
                    .px(px(24.))
                    .child(if uninstall {
                        "完成"
                    } else {
                        "打开 Pylaios"
                    }),
                )
            });
        row()
            .size_full()
            .child(
                drag()
                    .flex_none()
                    .w(relative(0.38))
                    .h_full()
                    .border_r_1()
                    .border_color(t.line)
                    .justify_center()
                    .child(gate(t, 168., open, false)),
            )
            .child(
                col()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .p(px(32.))
                    .pt(px(20.))
                    .child(
                        drag().mr(px(-16.)).justify_end().child(
                            tool("exit", "X", "关闭", t, cx, Self::close)
                                .when(busy, |d| d.opacity(0.4)),
                        ),
                    )
                    .child(
                        col()
                            .min_h_0()
                            .flex_1()
                            .relative()
                            .top(px(offset))
                            .opacity(fade)
                            .child(
                                bold(
                                    if busy {
                                        format!("正在{action}")
                                    } else if finished {
                                        done.into()
                                    } else {
                                        format!("{action} Pylaios")
                                    },
                                    26.,
                                    t.ink,
                                )
                                .line_height(px(36.)),
                            )
                            .child(
                                label(
                                    if busy {
                                        "不需要管理员权限。"
                                    } else if finished {
                                        after
                                    } else {
                                        lead
                                    },
                                    14.,
                                    t.sub,
                                )
                                .mt(px(4.))
                                .line_height(px(22.)),
                            )
                            .child(body)
                            .when(!outgoing && !self.wizard.error.is_empty(), |d| {
                                d.child(
                                    label(self.wizard.error.clone(), 13., t.error)
                                        .mt(px(8.))
                                        .max_h(px(62.))
                                        .id("setup-error")
                                        .overflow_y_scroll(),
                                )
                            })
                            .child(space())
                            .child(footer)
                            .when(outgoing, |d| d.child(div().absolute().inset_0().occlude())),
                    ),
            )
            .into_any_element()
    }
}
