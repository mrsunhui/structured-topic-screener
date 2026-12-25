//! Printable single-topic report. It is intentionally built from the same snapshots
//! as the UI: no recomputation from raw scores, no invented "final score".

use crate::error::{AppError, AppResult};
use crate::review::{self, DecisionRecord, OwnerResponseRecord, ReviewRoundRecord};
use crate::rubric::{sha256_hex, Rubric};
use crate::scoring::{Computed, GateMap, GateValue, ScoreMap};
use crate::store::{self, get_rubric_info, now_iso, verify_audit};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;

const REPORT_CSS: &str = r#"
:root { --ink:#25383d; --teal:#41656b; --line:#cad8d9; --gold:#8a7050; --danger:#8e3f36; --paper:#f5f8f7; }
* { box-sizing: border-box; }
body { margin: 0 auto; max-width: 980px; padding: 32px 28px 60px; font-family: "PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC", sans-serif; color: var(--ink); background: var(--paper); line-height: 1.65; font-size: 14px; }
.kicker { font-size: 12px; font-weight: 700; letter-spacing: .4px; color: var(--gold); }
h1 { font-size: 28px; line-height: 1.35; margin: 6px 0 8px; }
h2 { font-size: 19px; margin: 28px 0 10px; color: var(--teal); border-bottom: 1px solid var(--line); padding-bottom: 6px; }
h3 { font-size: 15px; margin: 20px 0 8px; color: var(--teal); }
p { margin: 6px 0; }
.sub { font-size: 16px; }
.meta { font-size: 12px; color: #66777c; }
.mono { font-family: "SFMono-Regular", Menlo, monospace; font-size: 11px; word-break: break-all; }
.callout { border-left: 4px solid var(--gold); background: #fbf4e7; border-radius: 6px; padding: 10px 14px; margin: 14px 0 18px; }
.callout.bad { border-left-color: var(--danger); background: #f9ece9; }
table { width: 100%; border-collapse: collapse; margin: 8px 0 16px; font-size: 13px; }
th, td { border-bottom: 1px solid #d8e3e3; padding: 6px 8px; text-align: left; vertical-align: top; }
th { background: #eaf2f1; font-size: 12px; }
tr:last-child td { border-bottom: 0; }
.num { text-align: right; white-space: nowrap; }
.pass { color: #2e6453; font-weight: 700; }
.fail { color: var(--danger); font-weight: 700; }
.na { color: #6f7f82; }
.small { font-size: 12px; color: #66777c; }
.pre { white-space: pre-wrap; overflow-wrap: anywhere; }
.totalbox { display: inline-block; border: 1px solid var(--line); border-radius: 10px; padding: 10px 20px; margin: 4px 0 8px; background: #eef4f3; }
.totalbox strong { font-size: 32px; line-height: 1.1; }
.band { color: var(--gold); font-weight: 800; font-size: 18px; margin-left: 12px; }
.dimbar { height: 8px; background: #e0eaea; border-radius: 99px; overflow: hidden; min-width: 90px; }
.dimfill { height: 100%; background: var(--teal); }
.dimfill.weak { background: var(--gold); }
.review-card { border: 1px solid var(--line); border-radius: 8px; padding: 12px 14px; margin: 10px 0 14px; background: #fcfefe; }
.reviewer { font-weight: 700; }
footer { margin-top: 36px; border-top: 1px solid var(--line); padding-top: 12px; font-size: 11px; color: #6e7e82; }
@media print { body { max-width: none; background: white; padding: 0; font-size: 11pt; } h2 { break-after: avoid; } table { break-inside: auto; } tr { break-inside: avoid; } .callout, .review-card { break-inside: avoid; } }
"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn val_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn n1(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.1}"))
        .unwrap_or_else(|| "—".to_string())
}

fn state_label(state: &str) -> &str {
    match state {
        "draft" => "编制中",
        "gate_failed" => "门槛未通过",
        "gate_passed" => "可自评",
        "self_scored" => "已自评",
        "in_review" => "评审中",
        "review_closed" => "已评审",
        "decided" => "已决定",
        "parked" => "暂缓",
        "archived" => "已归档",
        other => other,
    }
}

fn band_label(band: &str) -> &str {
    match band {
        "A" => "A · 可进入方案设计",
        "B" => "B · 修改后复评",
        "C" => "C · 暂缓",
        other => other,
    }
}

fn overall_label(s: &str) -> &str {
    match s {
        "continue" => "建议继续",
        "revise" => "修改后复评",
        "park" => "暂缓",
        other => other,
    }
}

fn decision_label(s: &str) -> &str {
    match s {
        "continue" => "继续",
        "revise" => "修改后复评",
        "park" => "暂缓",
        "archive" => "归档",
        other => other,
    }
}

fn dim_mean(comp: &Computed, code: &str) -> Option<f64> {
    comp.dimensions
        .iter()
        .find(|d| d.code == code)
        .and_then(|d| d.mean_04)
}

fn comp_of_submission(sub: &Value) -> Option<Computed> {
    let wrapper = sub.get("computed")?;
    let inner = wrapper.get("computed").unwrap_or(wrapper);
    serde_json::from_value(inner.clone()).ok()
}

struct ReviewView {
    round: ReviewRoundRecord,
    submissions: Vec<Value>,
    responses: Vec<OwnerResponseRecord>,
}

fn review_section(
    out: &mut String,
    self_comp: &Computed,
    rubric: &Rubric,
    reviews: &[ReviewView],
) -> AppResult<()> {
    if reviews.is_empty() {
        writeln!(out, "<p>尚未发起评审。</p>").unwrap();
        return Ok(());
    }

    for rv in reviews {
        let r = &rv.round;
        let status = match r.status.as_str() {
            "open" => "进行中",
            "closed" => "已关闭",
            "cancelled" => "已取消",
            other => other,
        };
        writeln!(out, "<div class=\"review-card\">").unwrap();
        writeln!(out, "<h3>第 {} 轮评审 · {}</h3>", r.round_no, esc(status)).unwrap();
        writeln!(
            out,
            "<div class=\"small\">开始 {} · 关闭 {}</div>",
            esc(&r.created_at),
            esc(r.closed_at.as_deref().unwrap_or("—"))
        )
        .unwrap();
        if r.status != "closed" {
            writeln!(out, "<p>本轮还没有关闭，报告不展示评审内容。</p>").unwrap();
            writeln!(out, "</div>").unwrap();
            continue;
        }

        if rv.submissions.is_empty() {
            writeln!(out, "<p>本轮没有收到评审提交。</p>").unwrap();
            writeln!(out, "</div>").unwrap();
            continue;
        }

        writeln!(out, "<table><thead><tr><th>评审人</th><th>总分</th><th>等级</th><th>建议</th></tr></thead><tbody>").unwrap();
        for sub in &rv.submissions {
            let stopped = sub["stopped_early"].as_bool().unwrap_or(false);
            if stopped {
                writeln!(
                    out,
                    "<tr><td class=\"reviewer\">{}</td><td colspan=\"3\">提前停止评分（门槛异议）</td></tr>",
                    esc(val_str(sub, "reviewer_code"))
                ).unwrap();
            } else {
                let c = comp_of_submission(sub);
                writeln!(
                    out,
                    "<tr><td class=\"reviewer\">{}</td><td class=\"num\">{}</td><td>{}</td><td>{}</td></tr>",
                    esc(val_str(sub, "reviewer_code")),
                    n1(c.as_ref().and_then(|x| x.total_100)),
                    esc(c.as_ref().and_then(|x| x.band.as_deref()).unwrap_or("—")),
                    esc(overall_label(val_str(sub, "overall_recommendation")))
                ).unwrap();
            }
        }
        writeln!(out, "</tbody></table>").unwrap();

        let scored: Vec<&Value> = rv
            .submissions
            .iter()
            .filter(|s| !s["stopped_early"].as_bool().unwrap_or(false))
            .collect();
        if !scored.is_empty() {
            writeln!(
                out,
                "<h3>维度均值对比（0–4）</h3><table><thead><tr><th>维度</th><th>自评</th>"
            )
            .unwrap();
            for sub in &scored {
                writeln!(out, "<th>{}</th>", esc(val_str(sub, "reviewer_code"))).unwrap();
            }
            writeln!(out, "</tr></thead><tbody>").unwrap();
            for dim in &rubric.dimensions {
                write!(
                    out,
                    "<tr><td>{} {}</td><td>{}</td>",
                    esc(&dim.code),
                    esc(&dim.name),
                    n1(dim_mean(self_comp, &dim.code))
                )
                .unwrap();
                for sub in &scored {
                    let m = comp_of_submission(sub).and_then(|c| dim_mean(&c, &dim.code));
                    write!(out, "<td>{}</td>", n1(m)).unwrap();
                }
                writeln!(out, "</tr>").unwrap();
            }
            writeln!(out, "</tbody></table>").unwrap();
        }

        for sub in &rv.submissions {
            let stopped = sub["stopped_early"].as_bool().unwrap_or(false);
            writeln!(
                out,
                "<div class=\"small\"><strong class=\"reviewer\">{}</strong>",
                esc(val_str(sub, "reviewer_code"))
            )
            .unwrap();
            if stopped {
                writeln!(
                    out,
                    " 提前停止评分（门槛异议）：<span class=\"pre\">{}</span>",
                    esc(val_str(sub, "gate_disagreement"))
                )
                .unwrap();
            } else {
                writeln!(
                    out,
                    " 意见：<span class=\"pre\">{}</span>",
                    esc(val_str(sub, "comments"))
                )
                .unwrap();
            }
            writeln!(out, "</div>").unwrap();
        }

        let by_sub: Vec<&OwnerResponseRecord> = rv.responses.iter().collect();
        if !by_sub.is_empty() {
            writeln!(out, "<h3>选题人回应</h3>").unwrap();
            for resp in by_sub {
                writeln!(
                    out,
                    "<p class=\"small\"><strong>{}</strong>：{}{}<br /><span class=\"pre\">{}</span></p>",
                    esc(if resp.disposition == "accept" { "采纳" } else if resp.disposition == "partial" { "部分采纳" } else { "不采纳" }),
                    esc(resp.issue_code.as_deref().unwrap_or("整体")),
                    "",
                    esc(&resp.response)
                ).unwrap();
            }
        }
        writeln!(out, "</div>").unwrap();
    }
    Ok(())
}

pub fn export_topic_report(
    conn: &rusqlite::Connection,
    exports_dir: &Path,
    topic_id: &str,
) -> AppResult<String> {
    let detail = store::get_topic_detail(conn, topic_id)?;
    let topic = &detail.topic;
    let current = detail
        .versions
        .iter()
        .find(|v| Some(v.id.as_str()) == topic.current_version_id.as_deref())
        .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "当前版本不存在"))?;
    let self_rec = detail
        .assessments
        .iter()
        .filter(|a| a.kind == "self" && a.status == "submitted" && a.topic_version_id == current.id)
        .max_by(|a, b| a.submitted_at.cmp(&b.submitted_at))
        .ok_or_else(|| {
            AppError::new(
                "NO_SUBMITTED_SELF",
                "当前版本还没有提交的自评，不能生成报告",
            )
        })?;
    let self_comp_value = self_rec
        .computed
        .as_ref()
        .and_then(|v| v.get("computed"))
        .cloned()
        .ok_or_else(|| AppError::new("SCORE_MISSING", "自评快照缺少计算结果"))?;
    let self_comp: Computed = serde_json::from_value(self_comp_value)?;
    let self_gates: GateMap = serde_json::from_value(self_rec.gate.clone())?;
    let self_scores: ScoreMap = serde_json::from_value(self_rec.scores.clone())?;
    let rubric_info = get_rubric_info(conn, Some(self_rec.rubric_version_id.as_str()))?;
    let rubric: Rubric = serde_json::from_value(rubric_info.content.clone())?;

    let all_decisions = review::list_decisions(conn, topic_id)?;
    let decisions: Vec<DecisionRecord> = all_decisions
        .into_iter()
        .filter(|d| d.topic_version_id == current.id)
        .collect();

    let mut review_views = Vec::new();
    for round in review::list_review_rounds(conn, topic_id)? {
        if round.topic_version_id != current.id {
            continue;
        }
        let (submissions, responses) = if round.status == "closed" {
            (
                review::list_review_submissions(conn, &round.id)?,
                review::list_owner_responses(conn, &round.id)?,
            )
        } else {
            (Vec::new(), Vec::new())
        };
        review_views.push(ReviewView {
            round,
            submissions,
            responses,
        });
    }

    let data_snapshot = json!({
        "topic": &detail.topic,
        "versions": &detail.versions,
        "assessments": &detail.assessments,
        "review_rounds": &review_views.iter().map(|v| json!({"round": v.round, "submissions": v.submissions, "responses": v.responses})).collect::<Vec<_>>(),
        "decisions": &decisions,
    });
    let data_sha = sha256_hex(serde_json::to_string(&data_snapshot)?.as_bytes());
    let generated_at = now_iso();
    let verify = verify_audit(conn)?;

    let content = current
        .content
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("未命名候选题");
    let mut out = String::new();
    out.push_str("<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\" /><title>");
    out.push_str(&esc(&format!("{content} · 筛查报告")));
    out.push_str("</title><style>");
    out.push_str(REPORT_CSS);
    out.push_str("</style></head><body>");
    writeln!(out, "<div class=\"kicker\">结构化选题成熟度筛查 v0.1</div>").unwrap();
    writeln!(out, "<h1>{}</h1>", esc(content)).unwrap();
    writeln!(
        out,
        "<p class=\"sub\">{} · 第 {} 版 · {}</p>",
        esc(&topic.code),
        current.version_no,
        esc(state_label(&topic.state))
    )
    .unwrap();
    writeln!(
        out,
        "<p class=\"meta\">报告生成：{}　|　评分规则 {} （content sha256 <span class=\"mono\">{}</span>）</p>",
        esc(&generated_at),
        esc(&rubric.rubric_id),
        esc(&rubric_info.content_sha256)
    ).unwrap();
    writeln!(
        out,
        "<p class=\"meta\">数据指纹 SHA-256：<span class=\"mono\">{data_sha}</span></p>"
    )
    .unwrap();
    out.push_str("<div class=\"callout\"><strong>内部筛查，不是已验证量表。</strong>本文是选题论证的讨论参考，不预测发表或研究成功；不能把分数当作正式测量值。</div>");

    writeln!(out, "<h2>结论摘要</h2>").unwrap();
    writeln!(
        out,
        "<div class=\"totalbox\"><strong>{}</strong><span class=\"band\">{}</span></div>",
        n1(self_comp.total_100),
        esc(self_comp
            .band
            .as_deref()
            .map(band_label)
            .unwrap_or("未分档"))
    )
    .unwrap();
    writeln!(
        out,
        "<p>最低维度：{} / 4　·　自评提交：{}　·　完整：{}</p>",
        n1(self_comp.min_dim),
        esc(self_rec.submitted_at.as_deref().unwrap_or("—")),
        if self_comp.complete { "是" } else { "否" }
    )
    .unwrap();
    let mut sorted_dims: Vec<_> = self_comp
        .dimensions
        .iter()
        .filter(|d| d.mean_04.is_some())
        .collect();
    sorted_dims.sort_by(|a, b| {
        a.mean_04
            .partial_cmp(&b.mean_04)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if !sorted_dims.is_empty() {
        writeln!(
            out,
            "<p>相对弱项：{}。</p>",
            sorted_dims
                .iter()
                .take(2)
                .map(|d| format!("{} {}（{}/4）", esc(&d.code), esc(&d.name), n1(d.mean_04)))
                .collect::<Vec<_>>()
                .join("、")
        )
        .unwrap();
    }
    for w in &self_comp.warnings {
        writeln!(out, "<p class=\"fail\">{}</p>", esc(w)).unwrap();
    }

    writeln!(out, "<h2>六道门槛</h2><table><thead><tr><th>代码</th><th>门槛</th><th>结论</th><th>理由/证据</th></tr></thead><tbody>").unwrap();
    for g in &rubric.gates {
        let entry = self_gates.get(&g.code);
        let (label, class) = match entry.map(|e| &e.value) {
            Some(GateValue::Pass) => ("通过", "pass"),
            Some(GateValue::Fail) => ("未通过", "fail"),
            Some(GateValue::Na) => ("不适用", "na"),
            None => ("未填写", "na"),
        };
        let note = entry.map(|e| e.note.as_str()).unwrap_or("");
        writeln!(out, "<tr><td>{}</td><td>{}<div class=\"small\">{}</div></td><td class=\"{}\">{}</td><td class=\"pre\">{}</td></tr>", esc(&g.code), esc(&g.text), esc(&g.description), class, label, esc(note)).unwrap();
    }
    writeln!(out, "</tbody></table>").unwrap();

    writeln!(out, "<h2>五维结果</h2><table><thead><tr><th>维度</th><th>权重</th><th>均值（0–4）</th><th>折算（百分制）</th><th>有效项</th><th>剖面</th></tr></thead><tbody>").unwrap();
    for d in &self_comp.dimensions {
        let weak = sorted_dims
            .first()
            .map(|x| x.code == d.code)
            .unwrap_or(false);
        let pct = d.mean_100.unwrap_or(0.0).clamp(0.0, 100.0);
        writeln!(out, "<tr><td>{} {}</td><td>{}%</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td><div class=\"dimbar\"><div class=\"dimfill {}\" style=\"width:{:.1}%\"></div></div></td></tr>", esc(&d.code), esc(&d.name), d.weight_bp as f64 / 100.0, n1(d.mean_04), n1(d.mean_100), d.n_used, if weak { "weak" } else { "" }, pct).unwrap();
    }
    writeln!(out, "</tbody></table>").unwrap();
    writeln!(out, "<p class=\"small\">M = 25 × Σ(wⱼ × Dⱼ)，权重和为 10000 bp。分档阈值为内部讨论值：A ≥ 80 且最低维度 ≥ 3；B 65–79 且最低维度 ≥ 2；其余 C。</p>").unwrap();

    writeln!(out, "<h2>17 项自评与证据摘要</h2>").unwrap();
    for dim in &rubric.dimensions {
        writeln!(out, "<h3>{} {}</h3><table><thead><tr><th>条目</th><th>分数</th><th>证据摘要</th></tr></thead><tbody>", esc(&dim.code), esc(&dim.name)).unwrap();
        for item in rubric.items.iter().filter(|i| i.dim == dim.code) {
            let entry = self_scores.get(&item.code);
            let score = match entry {
                Some(e) if e.na => "NA".to_string(),
                Some(e) => e
                    .score
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "未填".to_string()),
                None => "未填".to_string(),
            };
            let evidence = entry.map(|e| e.evidence.as_str()).unwrap_or("");
            writeln!(
                out,
                "<tr><td>{} {}</td><td class=\"num\">{}</td><td class=\"pre\">{}</td></tr>",
                esc(&item.code),
                esc(&item.name),
                score,
                esc(evidence)
            )
            .unwrap();
        }
        writeln!(out, "</tbody></table>").unwrap();
    }

    writeln!(out, "<h2>评审摘要</h2>").unwrap();
    review_section(&mut out, &self_comp, &rubric, &review_views)?;

    writeln!(out, "<h2>最终决定</h2>").unwrap();
    if decisions.is_empty() {
        writeln!(out, "<p>尚未记录最终决定。</p>").unwrap();
    } else {
        writeln!(
            out,
            "<table><thead><tr><th>时间</th><th>决定</th><th>理由</th></tr></thead><tbody>"
        )
        .unwrap();
        for d in &decisions {
            writeln!(
                out,
                "<tr><td class=\"small\">{}</td><td>{}</td><td class=\"pre\">{}</td></tr>",
                esc(&d.created_at),
                esc(decision_label(&d.decision)),
                esc(&d.rationale)
            )
            .unwrap();
        }
        writeln!(out, "</tbody></table>").unwrap();
    }

    writeln!(out, "<h2>审计状态</h2>").unwrap();
    if verify.ok {
        writeln!(
            out,
            "<p>审计链校验通过：{} 条事件，链头 <span class=\"mono\">{}</span>。</p>",
            verify.count,
            esc(verify.head.as_deref().unwrap_or("—"))
        )
        .unwrap();
    } else {
        writeln!(
            out,
            "<div class=\"callout bad\">审计链校验失败：{}；首个异常 seq={}。</div>",
            esc(&verify.message),
            verify.first_bad_seq.unwrap_or(0)
        )
        .unwrap();
    }
    writeln!(out, "<footer>这是本地生成的单题报告。页面不含网络请求。数据指纹用于核对报告对应的数据快照；报告导出会另记审计事件。<br />内部筛查，不是已验证量表。</footer>").unwrap();
    out.push_str("</body></html>");

    std::fs::create_dir_all(exports_dir)?;
    let safe_code: String = topic
        .code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let path = exports_dir.join(format!("report_{}_v{}.html", safe_code, current.version_no));
    std::fs::write(&path, out)?;
    store::append_event(
        conn,
        "owner",
        "REPORT_EXPORTED",
        "topic",
        topic_id,
        &json!({"path": path.to_string_lossy(), "data_sha256": data_sha}),
    )?;
    Ok(path.to_string_lossy().to_string())
}
