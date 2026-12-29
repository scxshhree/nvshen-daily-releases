//! Saved bound accounts retain the same sealed selection through foreground login.
use super::*;
use nvshen_core::accounts::{Binding, LoginAccount, SelectedLogin};

pub(super) enum SavedSelection {
    Bound(SelectedLogin, Binding),
    Unbound(LoginAccount),
}

pub(super) fn selected(
    app: &tauri::AppHandle, revision: Option<&str>, id: &str,
) -> Result<SavedSelection, String> {
    let store = store(app)?;
    select_from_store(&store,revision,id)
}

fn select_from_store(
    store: &Store, revision: Option<&str>, id: &str,
) -> Result<SavedSelection, String> {
    let snapshot = store.snapshot().map_err(|error| error.to_string())?;
    if snapshot.revision.as_deref() != revision {
        return Err("账号库已变化，请重新读取".into());
    }
    let row = snapshot.accounts.iter().find(|row| row.id == id)
        .ok_or("已保存账号不存在")?;
    if row.primary_role.is_some() {
        let selection = store.select_batch(revision, &[id.to_owned()])
            .map_err(|error| error.to_string())?;
        let (summary, selected) = selection.into_iter().next().ok_or("账号选择为空")?;
        let binding = summary.primary_role.ok_or("账号绑定角色缺失")?;
        Ok(SavedSelection::Bound(selected, binding))
    } else {
        // Unbound saved accounts can still query roles for an explicit binding.
        // They remain unowned for consuming daily-dungeon work.
        let account = store.login(id).map_err(|error| error.to_string())?;
        if account.account.as_str() != row.account || account.channel != row.channel
            || account.binding.is_some()
            || store.snapshot().map_err(|error| error.to_string())?.revision != snapshot.revision
        { return Err("账号库已变化，请重新读取".into()); }
        Ok(SavedSelection::Unbound(account))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvshen_core::accounts::NewAccount;

    #[test]
    fn invocation13_saved_bound_foreground_uses_a_sealed_selected_login() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("accounts.json"));
        let mut account=NewAccount::temporary(
            "saved-invocation13".into(),"saved-invocation13-secret".into(),Channel::Gjx,
        );
        account.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        let saved=store.add(None,account).unwrap();
        let raw=std::fs::read(root.path().join("accounts.json")).unwrap();
        let selected=select_from_store(
            &store,saved.revision.as_deref(),&saved.accounts[0].id,
        ).unwrap();
        assert!(matches!(selected,SavedSelection::Bound(_,binding) if binding.rid==7));
        assert_eq!(std::fs::read(root.path().join("accounts.json")).unwrap(),raw);
    }

    #[test]
    fn invocation13_saved_foreground_changed_revision_is_rejected_without_login_or_save() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("accounts.json"));
        let saved=store.add(None,NewAccount::temporary(
            "saved-invocation13".into(),"saved-invocation13-secret".into(),Channel::Gjx,
        )).unwrap();
        let path=root.path().join("accounts.json");
        let raw=std::fs::read(&path).unwrap();
        assert!(select_from_store(&store,None,&saved.accounts[0].id).is_err());
        assert_eq!(std::fs::read(path).unwrap(),raw);
    }

    #[test]
    fn invocation13_unbound_saved_login_remains_explicitly_unowned_without_auto_binding() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("accounts.json"));
        let saved=store.add(None,NewAccount::temporary(
            "unbound-invocation13".into(),"unbound-invocation13-secret".into(),Channel::Gjx,
        )).unwrap();
        let selected=select_from_store(
            &store,saved.revision.as_deref(),&saved.accounts[0].id,
        ).unwrap();
        assert!(matches!(selected,SavedSelection::Unbound(account) if account.binding.is_none()));
        assert!(store.snapshot().unwrap().accounts[0].primary_role.is_none());
    }
}
