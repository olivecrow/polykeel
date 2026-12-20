use crate::TransformPatch;
use polykeel_core::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::collections::BTreeSet;

// Validate at the wire boundary without propagating numeric wrapper types into the engine.
macro_rules! checked {
    ($($name:ident $(, $optional:ident)? : $ty:ty, |$v:ident| $test:expr;)+) => {$(
        pub fn $name<'de,D:Deserializer<'de>>(d:D)->Result<$ty,D::Error>{
            let $v=<$ty>::deserialize(d)?;
            if $test {Ok($v)} else {Err(D::Error::custom(concat!("expected ",stringify!($name))))}
        }
        $(pub fn $optional<'de,D:Deserializer<'de>>(d:D)->Result<Option<$ty>,D::Error>{
            $name(d).map(Some)
        })?
    )+};
}

checked! {
    version:u32, |x| x==1;
    units:String, |x| x=="m";
    confirmed:bool, |x| x;
    text,opt_text:String, |x| !x.is_empty();
    auto:String, |x| x=="auto";
    positive,opt_positive:f64, |x| x>0.0;
    nonnegative,opt_nonnegative:f64, |x| x>=0.0;
    nonzero:f64, |x| x!=0.0;
    unit,opt_unit:f64, |x| (0.0..=1.0).contains(&x);
    signed_unit,opt_signed_unit:f64, |x| (-1.0..=1.0).contains(&x);
    fraction,opt_fraction:f64, |x| x>0.0 && x<1.0;
    ratio:f64, |x| x>0.0 && x<=1.0;
    at_least_one,opt_at_least_one:f64, |x| x>=1.0;
    turn:f64, |x| x>0.0 && x<=360.0;
    angle,opt_angle:f64, |x| (0.0..=180.0).contains(&x);
    fov,opt_fov:f64, |x| x>0.0 && x<180.0;
    count,opt_count:u32, |x| x>0;
    count64,opt_count64:u64, |x| x>0;
    segments,opt_segments:u32, |x| x>=3;
    rings,opt_rings:u32, |x| x>=2;
    msaa,opt_msaa:u8, |x| matches!(x,1|2|4|8);
    dimensions:[u32;2], |x| !x.contains(&0);
    edge:[u32;2], |x| x[0]!=x[1];
    direction,opt_direction:DVec3, |x| x!=DVec3::ZERO;
    rotation,opt_rotation:DQuat, |x| x.to_array()!=[0.0;4];
    size2:DVec2, |x| x.min_element()>0.0;
    size3,opt_size3:DVec3, |x| x.min_element()>0.0;
    scale2,opt_scale2:DVec2, |x| x.abs().min_element()>0.0;
    scale3,opt_scale3:DVec3, |x| x.abs().min_element()>0.0;
    emission,opt_emission:DVec3, |x| x.min_element()>=0.0;
    rgba,opt_rgba:[f64;4], |x| x.iter().all(|v|(0.0..=1.0).contains(v));
    crop,opt_crop:[f64;4], |x| x[0]>=0.0 && x[1]>=0.0 && x[2]>0.0 && x[3]>0.0;
    hex_color:String, |x| matches!(x.len(),7|9) && x.starts_with('#') && x[1..].bytes().all(|b|b.is_ascii_hexdigit());
    digest:String, |x| x.len()==64 && x.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase());
    names,opt_names:Vec<String>, |x| valid_strings(&x, true);
    required_names,opt_required_names:Vec<String>, |x| !x.is_empty() && valid_strings(&x, true);
    texts,opt_texts:Vec<String>, |x| valid_strings(&x, false);
    nonempty_tags,opt_nonempty_tags:Vec<String>, |x| !x.is_empty() && valid_strings(&x, false);
    severities:Vec<Severity>, |x| x.iter().enumerate().all(|(i,s)|!x[..i].contains(s));
}

pub fn valid_strings(items: &[String], ids: bool) -> bool {
    items
        .iter()
        .all(|s| !s.is_empty() && (!ids || NodeId::new(s).is_ok()))
        && items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

pub fn metres() -> String {
    "m".into()
}
pub fn checked_id(s: String) -> Result<String, PolykeelError> {
    NodeId::new(&s)?;
    Ok(s)
}
pub(crate) fn checked_path(path: &str) -> Result<(), PolykeelError> {
    for segment in path.split('/') {
        NodeId::new(segment)?;
    }
    Ok(())
}
pub fn capture_path<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let path = String::deserialize(d)?;
    if !path.contains('/') {
        return Err(D::Error::custom("expected a placement path"));
    }
    checked_path(&path).map_err(D::Error::custom)?;
    Ok(path)
}
pub fn capture_paths<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let paths: Vec<String> = nonempty_set(d)?;
    for path in &paths {
        checked_path(path).map_err(D::Error::custom)?;
    }
    Ok(paths)
}
pub fn id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    checked_id(String::deserialize(d)?).map_err(D::Error::custom)
}
pub fn opt_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    id(d).map(Some)
}
pub fn min_items<'de, D: Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::deserialize(d)?;
    if items.len() < N {
        return Err(D::Error::custom(format!("expected at least {N} items")));
    }
    Ok(items)
}
pub fn unique<'de, D: Deserializer<'de>, T: Deserialize<'de> + Ord>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::<T>::deserialize(d)?;
    if items.iter().collect::<BTreeSet<_>>().len() != items.len() {
        return Err(D::Error::custom("duplicate item"));
    }
    Ok(items)
}
pub fn opt_unique<'de, D: Deserializer<'de>, T: Deserialize<'de> + Ord>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    unique(d).map(Some)
}
pub fn nonempty_set<'de, D: Deserializer<'de>, T: Deserialize<'de> + Ord>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let items = unique(d)?;
    if items.is_empty() {
        return Err(D::Error::custom("expected a nonempty set"));
    }
    Ok(items)
}
pub fn opt_nonempty_set<'de, D: Deserializer<'de>, T: Deserialize<'de> + Ord>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    nonempty_set(d).map(Some)
}

// A required field which explicitly accepts null (set_mask).
pub fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

pub mod transform {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Transform3, D::Error> {
        let trs = TransformPatch::deserialize(d)?;
        if trs == TransformPatch::default() {
            return Err(D::Error::custom("empty transform"));
        }
        Ok(Transform3 {
            translation: trs.translation.unwrap_or_default(),
            rotation: trs.rotation_xyzw.unwrap_or(DQuat::IDENTITY),
            scale: trs.scale.unwrap_or(DVec3::ONE),
        })
    }
    pub fn serialize<S: Serializer>(t: &Transform3, s: S) -> Result<S::Ok, S::Error> {
        TransformPatch {
            translation: Some(t.translation),
            rotation_xyzw: Some(t.rotation),
            scale: Some(t.scale),
        }
        .serialize(s)
    }
}

// serde_json::Value normally keeps only the last occurrence of a map key.
struct Strict(serde_json::Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{MapAccess, SeqAccess, Visitor};
        use serde_json::Value;
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Strict;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_unit<E>(self) -> Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strict, A::Error> {
                let mut values = Vec::new();
                while let Some(Strict(item)) = seq.next_element()? {
                    values.push(item)
                }
                Ok(Strict(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Strict, A::Error> {
                let mut values = serde_json::Map::new();
                while let Some(key) = object.next_key::<String>()? {
                    if values.contains_key(&key) {
                        return Err(A::Error::custom(format!("duplicate key {key}")));
                    }
                    values.insert(key, object.next_value::<Strict>()?.0);
                }
                Ok(Strict(Value::Object(values)))
            }
        }
        d.deserialize_any(Read)
    }
}

pub fn parse<T: serde::de::DeserializeOwned>(input: &str) -> Result<T, PolykeelError> {
    let error = |e: serde_json::Error| crate::invalid(e.to_string());
    let Strict(v) = serde_json::from_str(input).map_err(error)?;
    from_value(v)
}

pub(crate) fn from_value<T: serde::de::DeserializeOwned>(
    v: serde_json::Value,
) -> Result<T, PolykeelError> {
    let error = |e: serde_json::Error| crate::invalid(e.to_string());
    if has_null(&v) {
        return Err(crate::invalid("unexpected null"));
    }
    serde_json::from_value(v).map_err(error)
}

// Fields which are absent are skipped on the wire. serde_json encodes NaN and infinity as null.
pub fn has_null(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    match v {
        Value::Null => true,
        Value::Array(a) => a.iter().any(has_null),
        Value::Object(o) => o.iter().any(|(key, x)| {
            if key == "extensions" && x.is_object() {
                return false;
            }
            if key == "mask" && o.get("op").is_some_and(|op| op == "set_mask") && x.is_null() {
                return false;
            }
            has_null(x)
        }),
        _ => false,
    }
}
