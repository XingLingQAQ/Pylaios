use super::*;
use jiff::{Timestamp, tz::TimeZone};
use std::{cell::Cell, rc::Rc};
#[derive(Clone)]
struct Flow {
    ext: String,
    id: String,
    count: usize,
    from: f32,
    to: f32,
    weight: f32,
}
#[derive(Clone)]
struct Node {
    key: String,
    count: usize,
    y: f32,
    height: f32,
}
#[derive(Default)]
pub(super) struct History {
    scroll: ScrollHandle,
    filter: usize,
    rows: Vec<usize>,
    limit: usize,
    left: Vec<Node>,
    right: Vec<Node>,
    flows: Rc<Vec<Flow>>,
    started: Option<Instant>,
    height: f32,
    hover: Option<usize>,
    pair: Option<usize>,
    origin: Rc<Cell<Point<Pixels>>>,
}
fn nodes(counts: Vec<(String, usize)>, h: f32, unit: f32) -> Vec<Node> {
    let mut y = (h
        - counts.iter().map(|(_, n)| *n as f32 * unit).sum::<f32>()
        - 15. * counts.len().saturating_sub(1) as f32)
        / 2.;
    counts
        .into_iter()
        .map(|(key, count)| {
            let height = count as f32 * unit;
            let node = Node {
                key,
                count,
                y,
                height,
            };
            y += height + 15.;
            node
        })
        .collect()
}
fn relative_time(ts: i64) -> String {
    let d = pylaios_core::now_unix_secs().saturating_sub(ts);
    match d {
        ..60 => "刚刚".into(),
        60..3600 => format!("{} 分钟前", d / 60),
        3600..86400 => format!("{} 小时前", d / 3600),
        _ => format!("{} 天前", d / 86400),
    }
}
fn flow_at(flows: &[Flow], p: Point<Pixels>, width: f32) -> Option<usize> {
    let x = (f32::from(p.x) - 87.) / width;
    if !(0.0..=1.).contains(&x) {
        return None;
    }
    let mut lo = 0.;
    let mut hi = 1.;
    for _ in 0..12 {
        let m = (lo + hi) / 2.;
        if m * (1.5 + m * (m - 1.5)) < x {
            lo = m
        } else {
            hi = m
        }
    }
    let f = lo * lo * (3. - 2. * lo);
    let y = f32::from(p.y);
    flows
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let dist = (l.from + (l.to - l.from) * f - y).abs();
            (dist <= l.weight.max(5.) / 2.).then_some((i, dist))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}
impl Screen {
    pub(in crate::window) fn history_filter(&mut self) {
        let rows = arr(&self.data["history"]);
        let q = self.val("history").trim().to_lowercase();
        let filter = self.console.history.filter;
        let mut keys = HashMap::new();
        let mut ext_counts = HashMap::new();
        let mut left = vec![];
        let mut indices = vec![];
        for (i, r) in rows.iter().enumerate() {
            let ext = s(&r["ext"]);
            if filter != 0 && (filter == 2) != matches!(ext, "" | "folder") {
                continue;
            }
            let id = s(&r["app_or_profile_id"]);
            if !q.is_empty() {
                let name = keys
                    .entry(id)
                    .or_insert_with(|| index_text(&self.resolve(id).1));
                if !q.split_whitespace().all(|w| {
                    name.contains(w) || ext_label(ext).contains(w) || s(&r["dir_hash"]).contains(w)
                }) {
                    continue;
                }
            }
            indices.push(i);
            let count = ext_counts.entry(ext).or_insert(0);
            if *count == 0 {
                left.push(ext);
            }
            *count += 1;
        }
        left.sort_by_key(|ext| std::cmp::Reverse(ext_counts[ext]));
        left.truncate(8);
        let mut pairs: HashMap<(&str, &str), usize> = HashMap::new();
        let mut ids = Vec::new();
        let mut counts = HashMap::new();
        for &i in &indices {
            let r = &rows[i];
            let ext = s(&r["ext"]);
            if !left.contains(&ext) {
                continue;
            }
            let id = s(&r["app_or_profile_id"]);
            *pairs.entry((ext, id)).or_default() += 1;
            let count = counts.entry(id).or_insert(0);
            if *count == 0 {
                ids.push(id);
            }
            *count += 1;
        }
        let n = left.len().max(ids.len());
        let height = n as f32 * 27. + 12.;
        let unit = (height - 16. - 15. * n.saturating_sub(1) as f32)
            / pairs.values().sum::<usize>().max(1) as f32;
        let left = nodes(
            left.into_iter()
                .map(|k| (k.into(), ext_counts[k]))
                .collect(),
            height,
            unit,
        );
        let right = nodes(
            ids.into_iter().map(|k| (k.into(), counts[k])).collect(),
            height,
            unit,
        );
        let mut flows = vec![];
        let mut ends: Vec<_> = right.iter().map(|r| r.y).collect();
        for a in &left {
            let mut y = a.y;
            for (j, b) in right.iter().enumerate() {
                if let Some(&count) = pairs.get(&(a.key.as_str(), b.key.as_str())) {
                    let weight = count as f32 * unit;
                    flows.push(Flow {
                        ext: a.key.clone(),
                        id: b.key.clone(),
                        count,
                        from: y + weight / 2.,
                        to: ends[j] + weight / 2.,
                        weight,
                    });
                    y += weight;
                    ends[j] += weight;
                }
            }
        }
        self.console.history = History {
            filter,
            rows: indices,
            limit: 40,
            left,
            right,
            flows: Rc::new(flows),
            started: Some(Instant::now()),
            height,
            ..Default::default()
        };
    }
    fn chart(&mut self, width: f32, cx: &Cx) -> Stateful<Div> {
        let t = self.theme;
        let h = &self.console.history;
        let x = width - (width * 0.36).min(264.) - 3.;
        let dx = x - 87.;
        let focus = h.hover.or(h.pair);
        let origin = h.origin.clone();
        let flows = h.flows.clone();
        let start = h.started;
        let mut chart = div()
            .relative()
            .flex_none()
            .w_full()
            .mt(px(16.))
            .h(px(h.height))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let state = &mut this.console.history;
                let hit = flow_at(&state.flows, e.position - state.origin.get(), dx);
                if hit != state.hover {
                    state.hover = hit;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let state = &mut this.console.history;
                    let hit = flow_at(&state.flows, e.position - state.origin.get(), dx);
                    state.pair = hit.filter(|&i| Some(i) != state.pair);
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        origin.set(b.origin);
                        let elapsed = start
                            .filter(|_| !cx.reduce_motion())
                            .map_or(2., |s| s.elapsed().as_secs_f32());
                        if elapsed < 0.7 + (flows.len().saturating_sub(1) as f32 * 0.025).min(0.35)
                        {
                            w.request_animation_frame();
                        }
                        for (i, l) in flows.iter().enumerate() {
                            let pt = |x: f32, y: f32| b.origin + point(px(x), px(y));
                            let mut p = PathBuilder::stroke(px(l.weight.max(2.)));
                            p.move_to(pt(87., l.from));
                            let progress = bezier(
                                (elapsed - (i as f32 * 0.025).min(0.35)) / 0.7,
                                [0.2, 0.7, 0.2, 1.],
                            );
                            if progress == 0. {
                                continue;
                            }
                            // Split the actual cubic (de Casteljau), keeping the
                            // finished portion stationary as each ribbon grows.
                            let u = progress;
                            let y = l.to - l.from;
                            p.cubic_bezier_to(
                                pt(
                                    87. + dx * u * (1.5 + u * (u - 1.5)),
                                    l.from + y * u * u * (3. - 2. * u),
                                ),
                                pt(87. + dx * u * 0.5, l.from),
                                pt(87. + dx * u * (1. - 0.5 * u), l.from + y * u * u),
                            );
                            if let Ok(path) = p.build() {
                                w.paint_path(
                                    path,
                                    if focus == Some(i) {
                                        t.gate
                                    } else {
                                        t.ink.opacity(if t.dark { 0.12 } else { 0.09 })
                                    },
                                );
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        for node in &h.left {
            chart = chart.child(
                row()
                    .absolute()
                    .top(px(node.y))
                    .w(px(87.))
                    .h(px(node.height))
                    .justify_end()
                    .gap(px(12.))
                    .child(bold(ext_label(&node.key), 13., t.ink).truncate())
                    .child(div().w(px(3.)).h_full().bg(t.ink).rounded_full()),
            );
        }
        for node in h.right.clone() {
            let (i, name) = self.resolve(&node.key);
            chart = chart.child(
                row()
                    .absolute()
                    .left(px(x))
                    .top(px(node.y))
                    .w(px(width - x))
                    .h(px(node.height))
                    .gap(px(8.))
                    .child(div().w(px(3.)).h_full().bg(t.ink).rounded_full())
                    .when_some(i, |d, i| d.child(self.app_icon(i, 16.)))
                    .child(label(name, 13., t.ink).truncate())
                    .child(label(node.count.to_string(), 12., t.muted)),
            );
        }
        chart
            .id("flows")
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                if !on && this.console.history.hover.take().is_some() {
                    cx.notify();
                }
            }))
    }
    pub(super) fn history_view(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let width = (f32::from(w.viewport_size().width) - 64.).min(976.);
        let days = self.general()["history_days"].as_u64().unwrap_or_default();
        let msg = if self.general()["incognito"] == true {
            "无痕模式已开启，不会写入新记录。".to_string()
        } else if days == 0 {
            "记录不会自动清理。点一条流向，可以把习惯存成规则。".to_string()
        } else {
            format!("保留最近 {days} 天。点一条流向，可以把习惯存成规则。")
        };
        let mut body = col()
            .w(px(width))
            .pb(px(40.))
            .pt(px(20.))
            .child(
                row()
                    .justify_between()
                    .child(bold("打开记录", 22., t.ink))
                    .child(
                        button("prune", t, false, cx, move |this, _, cx| {
                            if days > 0 {
                                this.call("prune", Value::Null, cx)
                            }
                        })
                        .when(days == 0, |d| d.opacity(0.45).cursor_default())
                        .child(icon("Broom", 15., t.ink))
                        .child("清理过期"),
                    ),
            )
            .child(label(msg, 13., t.muted));
        if !self.console.history.flows.is_empty() {
            body = body.child(self.chart(width, cx));
        }
        let pair = self
            .console
            .history
            .pair
            .map(|i| self.console.history.flows[i].clone());
        if let Some(flow) = pair.clone() {
            let k = self.fx.enter(
                ("pair", self.console.history.pair.unwrap_or_default()),
                0.18,
            );
            let (i, name) = self.resolve(&flow.id);
            let covered = arr(&self.data["config"]["rules"]).iter().any(|r| {
                r["enabled"] == true
                    && r["action"] == "open"
                    && r["target"] == flow.id
                    && arr(&r["ext"]).iter().any(|v| v == &flow.ext)
            });
            body = body.child(
                row()
                    .opacity(k)
                    .overflow_hidden()
                    .when(k < 1., |d| d.max_h(px(56. * k)))
                    .p(px(12. * k))
                    .gap(px(12.))
                    .mt(px(12. * k))
                    .rounded(px(12.))
                    .bg(t.tint)
                    .child(
                        label(
                            format!(
                                "{} 用 {} 打开过 {} 次{}",
                                ext_label(&flow.ext),
                                name,
                                flow.count,
                                if covered { "，已经有规则了" } else { "" }
                            ),
                            13.,
                            t.ink,
                        )
                        .flex_1(),
                    )
                    .child(
                        click("clear-pair", cx, |this, _, _| {
                            this.console.history.pair = None
                        })
                        .child("取消选择"),
                    )
                    .when(i.is_some() && !covered, |d| {
                        d.child(
                            button("save-pair", t, true, cx, move |this, _, cx| {
                                this.rule_seed(&flow.ext, &flow.id, cx)
                            })
                            .child("存为规则"),
                        )
                    }),
            );
        }
        let filter = self.console.history.filter;
        body = body.child(
            row()
                .mt(px(28.))
                .mb(px(8.))
                .h(px(42.))
                .border_b_1()
                .border_color(t.line)
                .gap(px(16.))
                .children(
                    ["全部", "有后缀", "无后缀与文件夹"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| {
                            self.fx.tab(
                                ("history-tab", i),
                                n,
                                filter == i,
                                t,
                                cx,
                                move |this, _, _| {
                                    this.console.history.filter = i;
                                    this.history_filter();
                                },
                            )
                        }),
                )
                .child(space())
                .child(
                    self.search("history", "后缀、应用或目录指纹", false, w, cx)
                        .w(px(240.)),
                ),
        );
        // The animation renders many frames; do not copy or re-filter up to
        // 10,000 history entries on each one.
        let rows = &self.console.history.rows;
        let count = pair.as_ref().map_or(rows.len(), |p| p.count);
        let matches = rows
            .iter()
            .copied()
            .filter(|&i| {
                pair.as_ref().is_none_or(|p| {
                    let row = &self.data["history"][i];
                    p.ext == row["ext"] && p.id == row["app_or_profile_id"]
                })
            })
            .take(self.console.history.limit)
            .collect::<Vec<_>>();
        let limit = self.console.history.limit;
        let tz = TimeZone::system();
        let today = Timestamp::now().to_zoned(tz.clone()).date();
        let mut prev = None;
        for &i in &matches {
            let r = &self.data["history"][i];
            let id = s(&r["app_or_profile_id"]).to_owned();
            let target = id.clone();
            let ext = s(&r["ext"]).to_owned();
            let ts = r["timestamp"].as_i64().unwrap_or_default();
            let day = Timestamp::from_second(ts)
                .unwrap_or(Timestamp::UNIX_EPOCH)
                .to_zoned(tz.clone())
                .date();
            let day_label = if prev == Some(day) {
                String::new()
            } else if day == today {
                "今天".into()
            } else if today.yesterday().ok() == Some(day) {
                "昨天".into()
            } else {
                format!("{}月{}日", day.month(), day.day())
            };
            prev = Some(day);
            let dir = s(&r["dir_hash"]);
            let dir = if dir.is_empty() {
                "—".into()
            } else {
                format!("目录 {}", dir.chars().take(8).collect::<String>())
            };
            let (app, name) = self.resolve(&id);
            body = body.child(
                row()
                    .flex_none()
                    .h(px(48.))
                    .child(label(day_label, 13., t.muted).w(px(92.)))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl(px(12.))
                            .gap(px(12.))
                            .rounded(px(12.))
                            .hover(move |d| d.bg(t.wash))
                            .child(file_glyph(&ext, 28., t))
                            .child(label(ext_label(&ext), 13., t.ink).w(px(64.)).truncate())
                            .when_some(app, |d, i| d.child(self.app_icon(i, 18.)))
                            .child(label(name, 13., t.sub).flex_1().truncate())
                            .child(label(dir, 12., t.muted))
                            .child(
                                label(relative_time(ts), 12., t.muted)
                                    .text_right()
                                    .w(px(80.)),
                            )
                            .when(app.is_some(), |d| {
                                d.child(
                                    row()
                                        .child(tool(
                                            ("history-run", i),
                                            "Play",
                                            "启动应用",
                                            t,
                                            cx,
                                            move |this, _, cx| {
                                                this.call("launch", json!({"ref":id}), cx)
                                            },
                                        ))
                                        .child(tool(
                                            ("seed", i),
                                            "Signpost",
                                            "存为规则",
                                            t,
                                            cx,
                                            move |this, _, cx| this.rule_seed(&ext, &target, cx),
                                        )),
                                )
                            }),
                    ),
            );
        }
        if count > limit {
            body = body.child(
                button("more-history", t, false, cx, |this, _, _| {
                    this.console.history.limit += 60
                })
                .child(format!("再看 {} 条", (count - limit).min(60))),
            );
        } else if matches.is_empty() {
            body = body.child(
                center()
                    .h(px(120.))
                    .gap(px(16.))
                    .child(label(
                        if self.busy == "history" {
                            "正在读取打开记录…"
                        } else {
                            "没有符合条件的记录"
                        },
                        14.,
                        t.muted,
                    ))
                    .child(
                        button("takeover-settings", t, false, cx, |this, _, cx| {
                            this.go(3, cx)
                        })
                        .child("检查接管设置"),
                    ),
            );
        }
        let scroll = &self.console.history.scroll;
        div()
            .size_full()
            .relative()
            .child(
                col()
                    .id("history-page")
                    .track_scroll(scroll)
                    .pr(px(10.))
                    .size_full()
                    .overflow_y_scroll()
                    .items_center()
                    .child(body.flex_none()),
            )
            .child(scrollbar(scroll, t))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Flow, flow_at, point, px};
    #[test]
    fn flow_hit_testing_follows_curve_not_its_bounding_box() {
        let flows = [Flow {
            ext: "txt".into(),
            id: "app:notes".into(),
            count: 2,
            from: 20.,
            to: 120.,
            weight: 4.,
        }];
        assert_eq!(flow_at(&flows, point(px(137.), px(70.)), 100.), Some(0));
        assert_eq!(flow_at(&flows, point(px(137.), px(111.)), 100.), None);
        assert_eq!(flow_at(&flows, point(px(190.), px(120.)), 100.), None);
    }
}
