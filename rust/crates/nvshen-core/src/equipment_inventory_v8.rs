//! Original 10501+10505 response frames and exact aggregate item settlement.
//! A native quiet window retains observed pages; it never invents a server
//! completeness marker or an instance allocation the server did not publish.
use super::*;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InventoryWindow{pub(crate) request_cursor:u64,pub(crate) end_cursor:u64,pub(crate) frames:Vec<Frame>}
impl InventoryWindow{
    pub(crate) fn totals(&self,codec:&Codec)->Result<BTreeMap<u32,u64>,Error>{
        bounded(&self.frames)?;
        if self.frames[0].sequence!=self.request_cursor.checked_add(1).ok_or(Error::History)?||self.frames.last().is_none_or(|frame|frame.sequence!=self.end_cursor){return Err(Error::History);}
        let mut base=false;let mut instances=BTreeMap::<u32,Value>::new();
        for frame in &self.frames{
            let data=frame.data(codec)?;
            if matches!(frame.command,10301|10302|10305|10400|10403|10409|10510|10511|10512|11079|11080|11081|1199|10102){return Err(Error::History);}
            if !matches!(frame.command,10501|10505){continue;}
            if frame.command==10501{
                if base||data.as_object().is_none_or(|row|row.len()!=3)||data["volume"].as_u64().is_none()||data["open_times"].as_u64().is_none(){return Err(Error::Frame);}base=true;
            }else if !base||data.as_object().is_none_or(|row|row.len()!=1){return Err(Error::Frame);}
            let mut local=BTreeSet::new();
            for row in data["item_list"].as_array().ok_or(Error::Frame)?{
                let id=row["id"].as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or(Error::Frame)?;
                row["base_id"].as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or(Error::Frame)?;
                row["quantity"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or(Error::Frame)?;
                if !local.insert(id)||instances.get(&id).is_some_and(|old|old!=row){return Err(Error::History);}
                instances.entry(id).or_insert_with(||row.clone());
            }
        }
        if !base{return Err(Error::Frame);}
        let mut totals=BTreeMap::<u32,u64>::new();for item in instances.values(){
            let bid=item["base_id"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or(Error::Frame)?;
            let count=item["quantity"].as_u64().ok_or(Error::Frame)?;
            let total=totals.entry(bid).or_default();*total=total.checked_add(count).ok_or(Error::History)?;
        }Ok(totals)
    }
    pub(crate) fn retained_in(&self,frames:&[Frame])->Result<(),Error>{
        for original in &self.frames{
            if frames.iter().filter(|frame|frame.sequence==original.sequence).count()!=1||frames.iter().find(|frame|frame.sequence==original.sequence)!=Some(original){return Err(Error::History);}
        }Ok(())
    }
    pub(crate) fn has_material(&self,codec:&Codec,root:u32)->Result<bool,Error>{
        let(material,count)=Rules::bundled()?.material(root)?;Ok(self.totals(codec)?.get(&material).copied().unwrap_or(0)>=u64::from(count))
    }
    pub(crate) fn confirmed_delta(&self,codec:&Codec,after:&Self,root:u32)->Result<Value,Error>{
        let(material,count)=Rules::bundled()?.material(root)?;let before=self.totals(codec)?;let next=after.totals(codec)?;
        let get=|rows:&BTreeMap<u32,u64>,bid|rows.get(&bid).copied().unwrap_or(0);
        if get(&next,root).checked_sub(get(&before,root))!=Some(1)||get(&before,material).checked_sub(get(&next,material))!=Some(u64::from(count)){return Err(Error::Cost);}
        Ok(json!({"confirmedItems":1,"materialQuantityDecreaseConfirmed":true,"outputItemIncrementConfirmed":true,"materialBid":material,"materialDebit":count,"productBid":root,"productIncrement":1,"inventoryCompleteness":"OriginalResponseQuietWindow","materialInstanceAllocationConfirmed":false}))
    }
}
impl Rules{
    pub(crate) fn material(&self,root:u32)->Result<(u32,u32),Error>{
        if !ROOTS.contains(&root){return Err(Error::Preview);}let recipe=self.recipes.get(&root).ok_or(Error::Preview)?;
        if recipe.quantity!=3||recipe.coin!=COIN{return Err(Error::Preview);}Ok((recipe.material,recipe.quantity))
    }
}
