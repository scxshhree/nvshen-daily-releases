//! Python dict(value or {}) for the original composite's child derivation.
//! Raw saved input remains in Options; producers look up only named fields.
use super::*;
use std::collections::HashMap;

#[derive(Clone,Debug,PartialEq,Eq,Hash)]
enum Key { Null,Text(String),Unsigned(u64),Negative(i64),Float(u64) }
impl Key {
    fn capture(value:&Value)->Result<Self>{
        match value {
            Value::Null=>Ok(Self::Null),
            Value::String(value)=>Ok(Self::Text(value.clone())),
            Value::Bool(value)=>Ok(Self::Unsigned(u64::from(*value))),
            Value::Number(value)=>{
                if let Some(value)=value.as_i64(){return Ok(if value<0{Self::Negative(value)}else{Self::Unsigned(value as u64)});}
                if let Some(value)=value.as_u64(){return Ok(Self::Unsigned(value));}
                let value=value.as_f64().filter(|n|n.is_finite()).ok_or_else(bad)?;
                // Python bool/int/float keys compare by numeric value. Range
                // guards exclude the rounded 2^64 boundary before conversion.
                if value.fract()==0.0 {
                    if value>=0.0&&value<18446744073709551616.0{return Ok(Self::Unsigned(value as u64));}
                    if value<0.0&&value>=i64::MIN as f64{return Ok(Self::Negative(value as i64));}
                }
                Ok(Self::Float(value.to_bits()))
            },
            Value::Array(_)|Value::Object(_)=>Err(bad()),
        }
    }
}

pub(super) struct OriginalDictionary { entries:Vec<(Value,Value)> }
impl OriginalDictionary {
    pub(super) fn capture_with_items(original:&Value,items:Option<&Value>)->Result<Self>{
        let Some(items)=items else{return Self::capture(original);};
        Self::require_items(original,items)?;
        let mut translated=original.as_array().ok_or_else(bad)?.clone();
        for item in items.as_array().ok_or_else(bad)?{let row=item.as_array().ok_or_else(bad)?;let index=row[0].as_u64().and_then(|v|usize::try_from(v).ok()).ok_or_else(bad)?;translated[index]=json!([row[1],row[2]]);}
        Self::capture(&Value::Array(translated))
    }
    pub(super) fn require_items(original:&Value,items:&Value)->Result<()>{
        let original=original.as_array().ok_or_else(bad)?;let items=items.as_array().ok_or_else(bad)?;
        let expected=original.iter().enumerate().filter_map(|(index,row)|row.as_object().filter(|v|v.len()==2).map(|_|index)).collect::<Vec<_>>();
        if expected.is_empty()||expected.len()!=items.len(){return Err(bad());}
        for(index,item)in expected.into_iter().zip(items){
            let row=item.as_array().filter(|v|v.len()==3).ok_or_else(bad)?;
            if row[0].as_u64().and_then(|v|usize::try_from(v).ok())!=Some(index){return Err(bad());}
            let keys=original[index].as_object().ok_or_else(bad)?;let a=row[1].as_str().ok_or_else(bad)?;let b=row[2].as_str().ok_or_else(bad)?;
            if a==b||!keys.contains_key(a)||!keys.contains_key(b){return Err(bad());}
        }
        Ok(())
    }
    pub(super) fn capture(value:&Value)->Result<Self>{
        if original_empty(value){return Ok(Self{entries:vec![]});}
        let mut result=Self{entries:vec![]};let mut positions=HashMap::<Key,usize>::new();
        let mut insert=|key:Value,value:Value|->Result<()>{
            let typed=Key::capture(&key)?;
            if let Some(index)=positions.get(&typed){result.entries[*index].1=value;}
            else {positions.insert(typed,result.entries.len());result.entries.push((key,value));}
            Ok(())
        };
        match value {
            Value::Object(rows)=>for(key,value)in rows{insert(json!(key),value.clone())?;},
            Value::Array(rows)=>for row in rows{
                let(key,value)=match row {
                    Value::Array(pair)if pair.len()==2=>(pair[0].clone(),pair[1].clone()),
                    // Python's sequence update accepts a two-character string
                    // or a two-key mapping as one iterable two-element item.
                    Value::String(pair)=>{let mut chars=pair.chars();let a=chars.next().ok_or_else(bad)?;let b=chars.next().ok_or_else(bad)?;if chars.next().is_some(){return Err(bad());}(json!(a.to_string()),json!(b.to_string()))},
                    Value::Object(pair)if pair.len()==2=>{let mut keys=pair.keys();(json!(keys.next().ok_or_else(bad)?),json!(keys.next().ok_or_else(bad)?))},
                    _=>return Err(bad()),
                };
                insert(key,value)?;
            },
            _=>return Err(bad()),
        }
        Ok(result)
    }
    pub(super) fn named_fields(&self)->serde_json::Map<String,Value>{
        // A non-string key cannot equal any producer's literal string lookup.
        // Keep it in the ordered dictionary and in the original saved Value;
        // do not stringify it into a colliding named option.
        self.entries.iter().filter_map(|(key,value)|key.as_str().map(|key|(key.to_owned(),value.clone()))).collect()
    }
    #[cfg(test)]
    pub(super) fn entries(&self)->&[(Value,Value)]{&self.entries}
}

// Preserve the ordering of mapping-as-sequence items from the already held
// source bytes. serde_json's ordinary Value intentionally sorts object keys.
// Only this otherwise lost ordering is carried beside the unchanged raw Value.
enum OrderedJson { Scalar(Value),Array(Vec<OrderedJson>),Object(Vec<(String,OrderedJson)>) }
impl<'de> Deserialize<'de> for OrderedJson {
    fn deserialize<D:serde::Deserializer<'de>>(decoder:D)->std::result::Result<Self,D::Error>{
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value=OrderedJson;
            fn expecting(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{out.write_str("original JSON value")}
            fn visit_unit<E:serde::de::Error>(self)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(Value::Null))}
            fn visit_bool<E:serde::de::Error>(self,v:bool)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(json!(v)))}
            fn visit_i64<E:serde::de::Error>(self,v:i64)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(json!(v)))}
            fn visit_u64<E:serde::de::Error>(self,v:u64)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(json!(v)))}
            fn visit_f64<E:serde::de::Error>(self,v:f64)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(Value::Number(serde_json::Number::from_f64(v).ok_or_else(||E::custom("invalid finite JSON number"))?)))}
            fn visit_str<E:serde::de::Error>(self,v:&str)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(json!(v)))}
            fn visit_string<E:serde::de::Error>(self,v:String)->std::result::Result<Self::Value,E>{Ok(OrderedJson::Scalar(json!(v)))}
            fn visit_seq<A:serde::de::SeqAccess<'de>>(self,mut rows:A)->std::result::Result<Self::Value,A::Error>{let mut out=Vec::new();while let Some(value)=rows.next_element()?{out.push(value);}Ok(OrderedJson::Array(out))}
            fn visit_map<A:serde::de::MapAccess<'de>>(self,mut rows:A)->std::result::Result<Self::Value,A::Error>{
                let mut out=Vec::<(String,OrderedJson)>::new();let mut positions=HashMap::<String,usize>::new();
                while let Some((key,value))=rows.next_entry::<String,OrderedJson>()?{if let Some(index)=positions.get(&key){out[*index].1=value;}else{positions.insert(key.clone(),out.len());out.push((key,value));}}
                Ok(OrderedJson::Object(out))
            }
        }
        decoder.deserialize_any(Visitor)
    }
}
impl OrderedJson {
    fn value(&self)->Value{match self{Self::Scalar(v)=>v.clone(),Self::Array(rows)=>Value::Array(rows.iter().map(Self::value).collect()),Self::Object(rows)=>Value::Object(rows.iter().map(|(k,v)|(k.clone(),v.value())).collect())}}
}
pub(super) fn source_items(raw:&[u8],tasks:&Value)->Result<Value>{
    let raw=raw.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(raw);
    let OrderedJson::Object(rows)=serde_json::from_slice::<OrderedJson>(raw).map_err(|_|bad())?else{return Err(bad());};
    let mut out=serde_json::Map::new();
    for(key,child)in rows{
        if !["festival","actclaim","hangji","ts","starup"].contains(&key.as_str())||tasks.get(&key)!=Some(&child.value()){continue;}
        if let OrderedJson::Array(items)=child{
            let mut order=Vec::new();
            for(index,item)in items.into_iter().enumerate(){if let OrderedJson::Object(keys)=item{if keys.len()==2{order.push(json!([index,keys[0].0,keys[1].0]));}}}
            if !order.is_empty(){let order=Value::Array(order);OriginalDictionary::require_items(tasks.get(&key).ok_or_else(bad)?,&order)?;out.insert(key,order);}
        }
    }
    Ok(Value::Object(out))
}
