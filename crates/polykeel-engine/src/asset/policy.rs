use super::*;

#[derive(Deserialize)]
#[serde(untagged)]
enum Expected {
    Count(usize),
    /// Exact multiset of source group sets, independent of traversal order.
    Groups(Vec<BTreeSet<String>>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Assembly {
    Single(Expected),
    Parts(BTreeMap<String, Expected>),
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    #[default]
    Crossing,
    Interior,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Joint {
    parts: Option<[String; 2]>,
    groups: Option<[String; 2]>,
    components: Option<[usize; 2]>,
    bounds: Option<Aabb3>,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    required: bool,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    expected_components: Option<Assembly>,
    allowed_contacts: Vec<Joint>,
    require_normals: bool,
    require_uv: bool,
    pub(super) hidden_candidates: bool,
    #[serde(deserialize_with = "visibility::Settings::read")]
    pub(super) visibility: Option<visibility::Settings>,
    pub(super) z_fighting_distance: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            expected_components: None,
            allowed_contacts: vec![],
            require_normals: false,
            require_uv: false,
            hidden_candidates: false,
            visibility: None,
            z_fighting_distance: 0.00005,
        }
    }
}

impl Joint {
    fn validate(&self, f: &Facts) -> Result<()> {
        if let Some(b) = self.bounds
            && (!b.min.is_finite() || !b.max.is_finite() || !b.min.cmple(b.max).all())
        {
            return Err(invalid("invalid contact bounds"));
        }
        if self
            .parts
            .as_ref()
            .is_some_and(|v| v.iter().any(|p| !f.parts.contains_key(p)))
            || self.groups.as_ref().is_some_and(|v| {
                v.iter()
                    .any(|g| !f.groups.iter().any(|s| s.group.as_ref() == Some(g)))
            })
            || self
                .components
                .as_ref()
                .is_some_and(|v| v.iter().any(|&c| c >= f.components.len()))
        {
            return Err(invalid(
                "unknown part, group or component in allowed_contacts",
            ));
        }
        if self.parts.as_ref().is_none_or(|v| v[0] == v[1])
            && self.groups.as_ref().is_none_or(|v| v[0] == v[1])
            && self.components.is_none_or(|v| v[0] == v[1])
        {
            return Err(invalid(
                "a joint requires two distinct parts, groups or components",
            ));
        }
        if self.parts.is_none()
            && self.components.is_none()
            && let Some(groups) = &self.groups
        {
            for g in groups {
                let n = f.components.iter().filter(|c| c.groups.contains(g)).count();
                if n > 1 {
                    return Err(invalid(format!(
                        "ambiguous group {g}: qualify the joint with components"
                    )));
                }
            }
        }
        Ok(())
    }
    fn allows(&self, asset: &Asset, f: &Facts, h: &lint::Hit, kind: Kind) -> bool {
        if self.kind != kind
            || self.bounds.is_some_and(|b| {
                // A zone must cover the entire crossing, not only its midpoint.
                let extent = h.half_segment.abs();
                let tol = DVec3::splat(lint::CROSSING_EPS);
                !(h.point - extent).cmpge(b.min - tol).all()
                    || !(h.point + extent).cmple(b.max + tol).all()
            })
        {
            return false;
        }
        let pair = |ids: [usize; 2]| {
            ids.into_iter().enumerate().all(|(j, i)| {
                let s = asset.surface(i);
                self.parts.as_ref().is_none_or(|v| v[j] == s.part)
                    && self
                        .groups
                        .as_ref()
                        .is_none_or(|v| Some(&v[j]) == s.group.as_ref())
                    && self.components.is_none_or(|v| v[j] == f.labels[i])
            })
        };
        let [a, b] = h.faces;
        f.labels[a] != f.labels[b] && (pair([a, b]) || pair([b, a]))
    }
}

fn check_assembly(options: &Options, f: &Facts, issues: &mut facts::Issues) -> Result<()> {
    match &options.expected_components {
        Some(Assembly::Single(_)) if f.parts.len() != 1 => {
            return Err(invalid(
                "use a part-to-expectation map for multiple source parts",
            ));
        }
        Some(Assembly::Parts(m)) if m.keys().any(|p| !f.parts.contains_key(p)) => {
            return Err(invalid("unknown part in expected_components"));
        }
        _ => (),
    }
    let mut by_part = BTreeMap::new();
    for c in &f.components {
        by_part.entry(&c.part).or_insert_with(Vec::new).push(c);
    }
    for (part, shells) in by_part {
        let expected = match &options.expected_components {
            Some(Assembly::Single(s)) => Some(s),
            Some(Assembly::Parts(m)) => m.get(part),
            None => None,
        }
        .unwrap_or(&Expected::Count(1));
        let (n, match_groups) = match expected {
            Expected::Count(n) => (*n, true),
            Expected::Groups(sets) => {
                let mut want = sets.iter().collect::<Vec<_>>();
                let mut got = shells.iter().map(|s| &s.groups).collect::<Vec<_>>();
                want.sort_unstable();
                got.sort_unstable();
                (sets.len(), want == got)
            }
        };
        if n == 0 {
            return Err(invalid("expected_components must be positive"));
        }
        if n != shells.len() || !match_groups {
            let code = if shells.len() > n {
                "DISCONNECTED"
            } else {
                "COMPONENT_MISMATCH"
            };
            let i = shells.get(n).unwrap_or(&shells[0]).first_face;
            issues.entry(code).or_default().record(
                shells.len().abs_diff(n).max(1),
                &[i],
                lint::center(f.blas.triangle(i)),
            );
        }
    }
    Ok(())
}

fn example(asset: &Asset, f: &Facts, ids: &[usize], point: DVec3) -> Value {
    let records=ids.iter().map(|&i|{
        let s=asset.surface(i);
        json!({"face":i,"part":s.part,"component":f.labels[i],"group":s.group,"material":s.material})
    }).collect::<Vec<_>>();
    json!({"faces":records,"position":point})
}

struct Pair {
    count: usize,
    allowed: usize,
    sample: [usize; 2],
    point: DVec3,
    bounds: Aabb3,
}

fn contacts(
    asset: &Asset,
    f: &Facts,
    opt: &Options,
    issues: &mut facts::Issues,
    out: &mut Value,
    details: bool,
) -> Result<()> {
    for j in &opt.allowed_contacts {
        j.validate(f)?;
    }
    let mut matched = vec![false; opt.allowed_contacts.len()];
    let mut pairs = BTreeMap::new();
    let (mut allowed, mut unexpected) = (0usize, 0usize);
    for (hits, kind) in [(&f.contacts, Kind::Crossing), (&f.interior, Kind::Interior)] {
        for h in hits {
            if let Some(gap) = h.plane_gap {
                let code = if gap <= lint::CROSSING_EPS {
                    "COPLANAR_OVERLAP"
                } else {
                    "Z_FIGHTING"
                };
                issues.entry(code).or_default().record(1, &h.faces, h.point);
                continue;
            }
            let mut accepted = false;
            for (i, j) in opt.allowed_contacts.iter().enumerate() {
                if j.allows(asset, f, h, kind) {
                    matched[i] = true;
                    accepted = true;
                }
            }
            if accepted {
                allowed += 1;
            } else {
                unexpected += 1;
                let code = if kind == Kind::Interior {
                    "INTERIOR_OVERLAP"
                } else {
                    "PENETRATION"
                };
                issues.entry(code).or_default().record(1, &h.faces, h.point);
            }
            if details {
                let mut key = h.faces.map(|i| {
                    let s = asset.surface(i);
                    (
                        f.labels[i],
                        &s.part,
                        &s.group,
                        &s.material,
                        s.material_index,
                    )
                });
                key.sort_unstable();
                let name = if kind == Kind::Interior {
                    "interior"
                } else {
                    "crossing"
                };
                let b = Aabb3 {
                    min: h.point,
                    max: h.point,
                };
                let p = pairs.entry((name, key)).or_insert(Pair {
                    count: 0,
                    allowed: 0,
                    sample: h.faces,
                    point: h.point,
                    bounds: b,
                });
                p.allowed += usize::from(accepted);
                p.count += 1;
                p.bounds = p.bounds.union(b);
            }
        }
    }
    let mut missing = vec![];
    for (i, j) in opt.allowed_contacts.iter().enumerate() {
        if j.required && !matched[i] {
            missing.push(i);
        }
    }
    if !missing.is_empty() {
        issues.entry("MISSING_CONTACT").or_default().count = missing.len();
        out["missing_contact_indices"] = json!(missing);
    }
    out["contacts"] = json!({"allowed":allowed,"unexpected":unexpected});
    if details {
        out["contact_pairs"] = json!(
            pairs
                .into_iter()
                .map(|((name, _), p)| json!({
                    "kind":name,"count":p.count,"allowed":p.allowed,"bounds":p.bounds,
                    "example":example(asset,f,&p.sample,p.point)
                }))
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

pub(super) fn report(asset: &Asset, options: &Options, details: bool) -> Result<Value> {
    let f = asset.facts.as_ref().unwrap();
    let mut issues = f.issues.clone();
    let mut out = json!({"format":asset.source.layout.format,"join_seams":asset.source.layout.join_seams,"cost":f.cost,
        "parts":f.parts.len(),"components":f.components.len(),
        "closed_components":f.components.iter().filter(|c|c.closed).count()});
    let warnings = &asset.source.layout.warnings;
    if !warnings.is_empty() {
        issues.entry("MISSING_MATERIAL_FILE").or_default().count = warnings.len();
        out["warnings"] = json!(
            &warnings[..if details {
                warnings.len()
            } else {
                warnings.len().min(2)
            }]
        );
    }
    check_assembly(options, f, &mut issues)?;
    if options.require_normals && f.missing_normal.count > 0 {
        issues.insert("MISSING_NORMAL", f.missing_normal.clone());
    }
    if options.require_uv && f.missing_uv.count > 0 {
        issues.insert("MISSING_UV", f.missing_uv.clone());
    }
    contacts(asset, f, options, &mut issues, &mut out, details)?;
    let rays = if options.hidden_candidates {
        f.hidden.as_deref()
    } else {
        None
    };
    let raster = if options.visibility.is_some() {
        Some(
            f.visibility
                .as_ref()
                .ok_or_else(|| invalid("missing visibility measurement"))?
                .report(rays, details, &mut out),
        )
    } else {
        None
    };
    if let Some(candidates) = raster.as_deref().or(rays) {
        out["hidden_candidates"] = json!(candidates.len());
        if let Some(&i) = candidates.first() {
            issues.entry("HIDDEN_CANDIDATE").or_default().record(
                candidates.len(),
                &[i],
                lint::center(f.blas.triangle(i)),
            );
        }
        if details {
            out["candidate_faces"] = json!(candidates);
        }
    }
    let severity = |code: &str| match code {
        "PLANAR_REDUNDANCY" | "HIDDEN_CANDIDATE" => "info",
        "Z_FIGHTING" | "MISSING_MATERIAL_FILE" => "warning",
        _ => "error",
    };
    out["passed"] = json!(issues.keys().all(|code| severity(code) != "error"));
    out["counts"] = json!(
        issues
            .iter()
            .map(|(&code, issue)| (code, issue.count))
            .collect::<BTreeMap<_, _>>()
    );
    let mut order = issues.into_iter().collect::<Vec<_>>();
    order.sort_by_key(|(code, _)| match severity(code) {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    });
    out["findings"] = json!(
        order
            .iter()
            .take(if details { usize::MAX } else { 3 })
            .map(|(code, v)| {
                let examples = v
                    .examples
                    .iter()
                    .take(if details { 3 } else { 1 })
                    .map(|(ids, p)| example(asset, f, ids, *p))
                    .collect::<Vec<_>>();
                json!({"code":code,"count":v.count,"severity":severity(code),"examples":examples})
            })
            .collect::<Vec<_>>()
    );
    if details {
        out["part_costs"] = json!(f.parts);
        out["group_costs"] = json!(f.groups);
        out["surfaces"] = json!(asset.source.layout.surfaces);
        out["shells"] = json!(f.components);
        out["bounds"] = json!(asset.source.input.bounds);
    }
    Ok(out)
}
