use super::*;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cycle{pub(crate) reset:u32,pub(crate) raw:Value}
impl Cycle{
    pub(crate) fn parse(value:Value,now:i64)->Result<Self>{let reset=number(&value,"update_time")?;let _=number(&value,"look_id")?;if number(&value,"is_holiday")?>1||reset==0||now<0||now>=i64::from(reset)-600{return Err(bad());}let mut seen=BTreeSet::new();for row in array(&value,"list")?{if !seen.insert(number(row,"id")?){return Err(bad());}}Ok(Self{reset,raw:value})}
    pub(crate) fn current(&self,next:&Self,now:i64)->Result<()>{if self.reset!=next.reset||now>=i64::from(self.reset)-600||now<0{return Err(bad());}Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tile{pub(crate) line:u32,pub(crate) index:u32,pub(crate) event:u32,pub(crate) power:u32,pub(crate) hidden:bool,pub(crate) walk:bool,pub(crate) raw:Value}
impl Tile{
    pub(super) fn parse(value:Value)->Result<Self>{let line=number(&value,"line")?;let index=number(&value,"index")?;let hidden=number(&value,"is_hide")?;let walk=number(&value,"is_walk")?;if line==0||index==0||hidden>1||walk>1{return Err(bad());}let event=number(&value,"evt_id")?;Rules::bundled()?.event(event)?;Ok(Self{line,index,event,power:number(&value,"combat_power")?,hidden:hidden==1,walk:walk==1,raw:value})}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapState{pub(crate) floor:u32,pub(crate) map:u32,pub(crate) line:u32,pub(crate) index:u32,pub(crate) can_reward:bool,pub(crate) claimed:bool,pub(crate) tiles:Vec<Tile>,pub(crate) raw:Value}
impl MapState{
    pub(crate) fn parse(value:Value)->Result<Self>{
        let floor=number(&value,"floor")?;let map=number(&value,"map_id")?;let line=number(&value,"line")?;let index=number(&value,"index")?;let can=number(&value,"is_can_reward")?;let claimed=number(&value,"is_reward")?;
        if floor>3||can>1||claimed>1{return Err(bad());}let mut seen=BTreeSet::new();let mut tiles=Vec::new();
        for row in array(&value,"tile_list")?{let tile=Tile::parse(row.clone())?;if !seen.insert((tile.line,tile.index))||tiles.len()>=4096{return Err(bad());}tiles.push(tile);}
        if floor==0{if !tiles.is_empty()||line!=0||index!=0||can!=0||claimed!=0{return Err(bad());}}
        else{if !seen.contains(&(line,index))||tiles.is_empty(){return Err(bad());}let rules=Rules::bundled()?;
            let config=rules.0["maps"].as_object().ok_or_else(bad)?.values().find(|config|config["map_id"]==map||config["first_map_id"]==map).ok_or_else(bad)?;if number(config,"floor")?!=floor{return Err(bad());}}
        Ok(Self{floor,map,line,index,can_reward:can==1,claimed:claimed==1,tiles,raw:value})
    }
    pub(crate) fn reachable(&self,tile:&Tile)->bool{tile.line<=self.line||tile.line==self.line.saturating_add(1)&&tile.index.abs_diff(self.index)==1}
    pub(crate) fn tile(&self,line:u32,index:u32)->Result<&Tile>{self.tiles.iter().find(|tile|tile.line==line&&tile.index==index).ok_or_else(bad)}
    pub(crate) fn same_cycle_floor(&self,next:&Self)->Result<()>{if self.floor!=next.floor||self.map!=next.map{return Err(bad());}Ok(())}
}
