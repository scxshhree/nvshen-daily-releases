
                  (async () => {
                    const invoke = window.__TAURI_INTERNALS__.invoke;
                    const waitForUi = async predicate => {
                      for(let attempt=0;attempt<40;attempt++) {
                        if(predicate()) return true;
                        await new Promise(resolve=>setTimeout(resolve,25));
                      }
                      return false;
                    };
                    const check = {coreConnected:false,catalogMatches:false,executionBlocked:false,
                                   invalidTaskRejected:false,navigationWorks:false,noHorizontalOverflow:false,loginBoundaryVerified:false,accountStoreVerified:false,accountDiagnostics:null,settingsStoreVerified:false,taskRuntimeVerified:false,taskRuntimeDiagnostics:null,activityBoundaryVerified:false,batchBoundaryVerified:false,rewardParametersVerified:false,rewardDiagnostics:null,moduleParametersVerified:false,moduleDiagnostics:null,giftCodePreviewVerified:false,stargodBoundaryVerified:false,stargodDiagnostics:null,diamondLedgerVerified:false,desktopLifecycleVerified:false,desktopDiagnostics:null,migrationStartupVerified:false,migrationStartupDiagnostics:null};
                    try {
                      const startupMigration = await invoke('migration_snapshot');
                      check.migrationStartupDiagnostics = startupMigration;
                      check.migrationStartupVerified = startupMigration.busy === false && startupMigration.paused === false &&
                        startupMigration.restartRequired === false && startupMigration.error === null;
                      const status = await invoke('core_status');
                      const tasks = await invoke('task_catalog');
                      check.coreConnected = status.codecVerified === true && status.transport === 'offline';
                      check.catalogMatches = tasks.length === status.tasks && tasks.length > 0 &&
                        new Set(tasks.map(task=>task.key)).size === tasks.length;
                      const plan = await invoke('inspect_plan',{keys:['recruit']});
                      const originalPrefix = [
                        "resources","sign","mail","dailygift","online","goldtouch","mainquest",
                        "feat","7day","yueka","actbox","fund","vipgift","gapscan",
                        "bag","friendenergy","dramabox","hallows","shops","hangji","lucky",
                        "eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp",
                        "homepet","ts","festival","orderact","giftcode","donate","tower",
                        "equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun",
                        "arena","usegift","guildboss","guildbox","crossarena","interstellar","labyrinth",
                        "crossladder",
                      ];
                      const migratedTail = [
                        "stargodup","wish","trial","training","exchange","mallbuy","mallbuy_daily",
                        "arenateam","arenamany","practise","primus","heaven","element","bossrealm",
                        "helper","blackshop","guildsecret","gemrealm","elitematch","homeworld","halidom",
                        "yanfu","act_weekly","act_biweekly","act_daily","act_perm","act_other","reset_daily",
                        "reset_2day","reset_3day","reset_weekly","reset_biweekly","reset_season","recruit","endless2",
                        "sweep","festivalclaim","endless","heavenruins","actclaim","starup","chains",
                        "valentine","totem","guildwar","actchain",
                      ];
                      const expectedEnabledKeys = [...originalPrefix,...migratedTail];
                      const catalogKeys = tasks.map(task=>task.key);
                      const enabledKeys = status.executableTaskKeys;
                      const enabledKeySet = new Set(enabledKeys);
                      const fullPlan = await invoke('inspect_plan',{keys:enabledKeys});
                      const oldGuildPlan = await invoke('inspect_plan',{keys:['guildboss','guildrace']});
                      const currentCatalogEnabled = enabledKeys.length === status.executableTasks &&
                        enabledKeySet.size === enabledKeys.length && enabledKeys.length === catalogKeys.length - 1 &&
                        enabledKeys.length === expectedEnabledKeys.length &&
                        enabledKeys.every((key,index)=>key === expectedEnabledKeys[index]) &&
                        catalogKeys.every(key=>key === 'guildrace' || enabledKeySet.has(key)) &&
                        !oldGuildPlan.runnable && fullPlan.runnable;
                      const queryPlan = await invoke('inspect_plan',{keys:['resources']});
                      let missingSessionRejected=false, recruitWithoutSessionRejected=false, mixedPlanRejected=false;
                      try {await invoke('execute_tasks',{keys:['resources'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {missingSessionRejected=true;}
                      try {await invoke('execute_tasks',{keys:['recruit'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {recruitWithoutSessionRejected=true;}
                      try {await invoke('execute_tasks',{keys:['resources','recruit'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {mixedPlanRejected=true;}
                      check.executionBlocked = plan.runnable && missingSessionRejected && recruitWithoutSessionRejected && mixedPlanRejected;
                      const towerPlan = await invoke('inspect_plan',{keys:['resources','tower']});
                      let towerWithoutSessionRejected=false;
                      try {await invoke('execute_tasks',{keys:['tower'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {towerWithoutSessionRejected=true;}
                      const passPlan = await invoke('inspect_plan',{keys:['resources','battlepass']});
                      let passWithoutSessionRejected = false, passInvalidLimitRejected = false;
                      try {await invoke('execute_tasks',{keys:['battlepass'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {passWithoutSessionRejected=true;}
                      const dispatchPlan = await invoke('inspect_plan',{keys:['hangji','dispatch','resources']});
                      let dispatchWithoutSessionRejected = false;
                      try {await invoke('execute_tasks',{keys:['dispatch'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {dispatchWithoutSessionRejected=true;}
                      const stonedunPlan = await invoke('inspect_plan',{keys:['stonedun','resources']});
                      const arenaPlan = await invoke('inspect_plan',{keys:['arena','resources']});
                      let arenaWithoutSessionRejected = false;
                      try {await invoke('execute_tasks',{keys:['arena'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {arenaWithoutSessionRejected=true;}
                      let stonedunWithoutSessionRejected = false;
                      try {await invoke('execute_tasks',{keys:['stonedun'],generation:1,rid:7,serverId:'ns_300'});} catch (_) {stonedunWithoutSessionRejected=true;}
                      check.taskRuntimeVerified=queryPlan.runnable && towerPlan.runnable && passPlan.runnable && dispatchPlan.runnable && stonedunPlan.runnable && arenaPlan.runnable && arenaWithoutSessionRejected && stonedunWithoutSessionRejected && dispatchWithoutSessionRejected && passWithoutSessionRejected && towerWithoutSessionRejected && missingSessionRejected && mixedPlanRejected && currentCatalogEnabled && recruitWithoutSessionRejected;
                      check.taskRuntimeDiagnostics={queryRunnable:queryPlan.runnable,missingSessionRejected,recruitWithoutSessionRejected,mixedPlanRejected,currentCatalogEnabled,
                        enabledKeys:status.executableTaskKeys,entryVerified:check.taskRuntimeVerified,
                        passPlanRunnable:passPlan.runnable,passWithoutSessionRejected,
                        dispatchPlanRunnable:dispatchPlan.runnable,dispatchWithoutSessionRejected,
                        stonedunPlanRunnable:stonedunPlan.runnable,stonedunWithoutSessionRejected,
                        arenaPlanRunnable:arenaPlan.runnable,arenaWithoutSessionRejected};
                      let missingActivitySessionRejected=false;
                      try {await invoke('query_activity_snapshot',{generation:1,rid:7,serverId:'ns_300',force:false});} catch (_) {missingActivitySessionRejected=true;}
                      let missingActivityDetailSessionRejected=false;
                      try {await invoke('query_activity_detail',{generation:1,rid:7,serverId:'ns_300',bid:991036,force:false});} catch (_) {missingActivityDetailSessionRejected=true;}
                      let invalidPlanRejected=false,invalidExecutionRejected=false;
                      try { await invoke('inspect_plan',{keys:['__invalid__']}); } catch (_) { invalidPlanRejected=true; }
                      try { await invoke('execute_tasks',{keys:['__invalid__'],generation:1,rid:7,serverId:'ns_300'}); } catch (_) { invalidExecutionRejected=true; }
                      check.invalidTaskRejected=invalidPlanRejected && invalidExecutionRejected;
                      await new Promise(resolve => setTimeout(resolve,250));
                      const taskButton = [...document.querySelectorAll('nav button')].find(b => b.title === '任务中心');
                      taskButton?.click();
                      await new Promise(resolve => setTimeout(resolve,100));
                      const visibleTaskKeys = [...document.querySelectorAll('.task-row')].map(row => row.dataset.taskKey);
                      const exposedTaskKeys = tasks.map(task => task.key).filter(key => key !== 'endless' && key !== 'heroexpedit');
                      check.navigationWorks = document.querySelector('h1')?.textContent === '任务中心' &&
                        visibleTaskKeys.length === exposedTaskKeys.length && exposedTaskKeys.every(key => visibleTaskKeys.includes(key));
                      check.noHorizontalOverflow = document.documentElement.scrollWidth <= innerWidth;
                      document.querySelector('nav button[title="日常副本"]')?.click();
                      const lobby = () => document.querySelector('section[aria-label="日常副本大厅"]');
                      const lobbyRows = () => [...(lobby()?.querySelectorAll('[data-dungeon-key]') || [])];
                      const ordinaryLobby = () => {
                        const keys = new Set(lobbyRows().map(row => row.dataset.dungeonKey));
                        return keys.size === 28 && lobbyRows().length === keys.size &&
                          keys.has('guildboss') && !keys.has('guildrace');
                      };
                      const lobbyReady = await waitForUi(() => ordinaryLobby() &&
                        !!lobby()?.querySelector('input[aria-label="搜索副本任务"]'));
                      const lobbyActions = ['日常 Plus','宝石专杀','跨服天梯','运行全部'];
                      const lobbyBlocked = lobbyActions.every(label =>
                        [...(lobby()?.querySelectorAll('button') || [])].some(b => b.textContent.trim() === label && b.disabled));
                      let lobbySearch = false;
                      if (lobbyReady) {
                        const search = lobby().querySelector('input[aria-label="搜索副本任务"]');
                        const task = tasks.find(row => row.key === 'crossladder');
                        if (task) {
                          search.value = task.name;
                          search.dispatchEvent(new Event('input',{bubbles:true}));
                          lobbySearch = await waitForUi(() => lobbyRows().length === 1 && lobbyRows()[0].dataset.dungeonKey === task.key);
                          search.value = '';
                          search.dispatchEvent(new Event('input',{bubbles:true}));
                          lobbySearch = lobbySearch && await waitForUi(ordinaryLobby);
                        }
                      }
                      check.taskRuntimeDiagnostics.lobbyNavigation = {lobbyReady,lobbyBlocked,lobbySearch};
                      check.navigationWorks = check.navigationWorks && lobbyReady && lobbyBlocked && lobbySearch;
                      [...document.querySelectorAll('nav button')].find(b => b.title === '活动')?.click();
                      await new Promise(resolve => setTimeout(resolve,100));
                      check.activityBoundaryVerified=missingActivitySessionRejected && missingActivityDetailSessionRejected && !!document.querySelector('.activity-overview') &&
                        !!document.querySelector('button[aria-label="刷新活动"][disabled]');
                      const login = await invoke('login_snapshot');
                      let forgedRejected = false, emptyRejected = false;
                      try { await invoke('enter_login_role',{generation:1,rid:7,serverId:'ns_300'}); } catch (_) { forgedRejected = true; }
                      try { await invoke('query_login_roles',{account:'',password:'',channel:'gjx',serverId:null}); } catch (_) { emptyRejected = true; }
                      check.loginBoundaryVerified = !login.connected && login.roles.length === 0 && forgedRejected && emptyRejected;
                      const empty = await invoke('saved_accounts');
                      const saved = await invoke('add_saved_account',{revision:empty.revision,account:'native-fixture-account',password:'native-fixture-password',channel:'gjx'});
                      const accountId = saved.accounts[0].id;
                      let staleRejected = false;
                      try { await invoke('remove_saved_account',{revision:null,id:accountId}); } catch (_) { staleRejected = true; }
                      const edited = await invoke('edit_saved_account',{revision:saved.revision,id:accountId,edit:{account:'native-fixture-account',channel:'gjx',note:'Native Fixture',enabled:false,password:null,clearBinding:false}});
                      [...document.querySelectorAll('nav button')].find(b => b.title === '账号管理')?.click();
                      await new Promise(resolve => setTimeout(resolve,200));
                      const tableVisible = document.querySelector('main')?.textContent.includes('Native Fixture');
                      [...document.querySelectorAll('button')].find(b => b.textContent.trim() === '添加账号')?.click();
                      await new Promise(resolve => setTimeout(resolve,80));
                      const editor = document.querySelector('.account-editor-form');
                      const fill = (input,value) => { if (input) { input.value = value; input.dispatchEvent(new Event('input',{bubbles:true})); } };
                      fill(editor?.querySelector('input[placeholder="账号"]'),'native-ui-fixture');
                      fill(editor?.querySelector('input[type="password"]'),'native-ui-password');
                      fill(editor?.querySelector('input[placeholder="备注"]'),'Native Account Note');
                      editor?.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));
                      for (let index = 0; index < 40 && document.querySelector('.account-editor-form'); index++) {
                        await new Promise(resolve => setTimeout(resolve,50));
                      }
                      const afterUi = await invoke('saved_accounts');
                      const uiSaved = afterUi.accounts.some(row => row.account === 'native-ui-fixture' && row.note === 'Native Account Note') && !document.querySelector('.account-editor-form');
                      const removed = await invoke('remove_saved_account',{revision:afterUi.revision,id:accountId});
                      // Refresh the visible store before exercising the confirmation dialog.
                      document.querySelector('button[aria-label="刷新账号"]')?.click();
                      await new Promise(resolve => setTimeout(resolve,80));
                      document.querySelector('button[aria-label="移除native-ui-fixture"]')?.click();
                      await new Promise(resolve => setTimeout(resolve,80));
                      [...document.querySelectorAll('.account-editor button')].find(b => b.textContent.trim() === '移除')?.click();
                      await new Promise(resolve => setTimeout(resolve,120));
                      const reopened = await invoke('saved_accounts');
                      check.accountDiagnostics = {initial:empty.accounts.length,saved:saved.accounts.length,staleRejected,edited:edited.accounts[0].enabled,
                        tableVisible,uiSaved,afterUi:afterUi.accounts.length,removed:removed.accounts.length,reopened:reopened.accounts.length};
                      check.accountStoreVerified = empty.accounts.length === 0 && saved.accounts.length === 1 && staleRejected &&
                        edited.accounts[0].enabled === false && !JSON.stringify(saved).includes('native-fixture-password') &&
                        !JSON.stringify(saved).includes('passwordProtected') && tableVisible && uiSaved && removed.accounts.length === 1 && reopened.accounts.length === 0;
                      const preferences = await invoke('workspace_settings');
                      const configured = await invoke('save_workspace_settings',{revision:preferences.revision,workspace:{dense:false,autoReconnect:false},selected:['sign']});
                      let wrongTypeRejected = false, staleSettingsRejected = false;
                      try { await invoke('save_task_parameters',{revision:configured.revision,key:'date',patch:{times:true}}); } catch (_) {wrongTypeRejected = true;}
                      try { await invoke('save_task_parameters',{revision:null,key:'date',patch:{times:2}}); } catch (_) {staleSettingsRejected = true;}
                      const taskConfigured = await invoke('save_task_parameters',{revision:configured.revision,key:'date',patch:{times:2}});
                      const careProfile = await invoke('care_profile',{accountId:null});
                      const care = careProfile.value;
                      care.gem.assassinate = true; care.gem.target_name = 'Native Fixture'; care.gem.target_rid = 0;
                      const careConfigured = await invoke('save_care_profile',{revision:careProfile.revision,accountId:null,profileKey:careProfile.profileKey,value:care});
                      const savedPreset = await invoke('save_task_preset',{revision:careConfigured.revision,name:'Native Fixture Settings'});
                      const presetKey = Object.keys(savedPreset.presets).find(key => savedPreset.presets[key].name === 'Native Fixture Settings');
                      const afterPreset = await invoke('delete_task_preset',{revision:savedPreset.revision,key:presetKey});
                      const reopenedSettings = await invoke('workspace_settings');
                      const recoveryState = await invoke('login_snapshot');
                      [...document.querySelectorAll('nav button')].find(b => b.title === '全天托管')?.click();
                      await new Promise(resolve => setTimeout(resolve,150));
                      const careUiVisible = !!document.querySelector('.care-preferences') && document.querySelector('main')?.textContent.includes('日常补做');
                      check.settingsStoreVerified = preferences.revision === null && configured.selected.join() === 'sign' &&
                        wrongTypeRejected && staleSettingsRejected && taskConfigured.params.date.times === 2 &&
                        reopenedSettings.care.gem.assassinate && reopenedSettings.care.gem.target_name === 'Native Fixture' &&
                        reopenedSettings.care.gem.target_rid === 0 && reopenedSettings.revision === afterPreset.revision &&
                        !reopenedSettings.workspace.dense && !recoveryState.autoReconnect && careUiVisible;
                      [...document.querySelectorAll('nav button')].find(b => b.title === '设置')?.click();
                      await waitForUi(()=>document.querySelector('[aria-label="紧凑列表"]')?.getAttribute('aria-checked') === 'false');
                      [...document.querySelectorAll('nav button')].find(b => b.title === '任务中心')?.click();
                      await waitForUi(()=>!!document.querySelector('button[aria-label="查看每日簽到"]'));
                      const selectAll = document.querySelector('[aria-label="选择当前任务"]');
                      if (selectAll?.getAttribute('aria-checked') !== 'true') selectAll?.click();
                      await waitForUi(()=>selectAll?.getAttribute('aria-checked') === 'true');
                      const saveSelection = [...document.querySelectorAll('.task-footer button')].find(button => button.textContent.trim() === '保存选择');
                      saveSelection?.click();
                      let allSelection;
                      for(let attempt=0;attempt<40;attempt++){
                        allSelection = await invoke('workspace_settings');
                        if(allSelection.selected.includes('endless2'))break;
                        await new Promise(resolve=>setTimeout(resolve,50));
                      }
                      const taskSelectionVerified = allSelection.selected.includes('endless2') && !allSelection.selected.includes('endless') &&
                        allSelection.selected.includes('interstellar') && allSelection.selected.includes('labyrinth') && !allSelection.selected.includes('reset_2day');
                      check.settingsStoreVerified = check.settingsStoreVerified && taskSelectionVerified;
                      check.taskRuntimeDiagnostics.taskSelectionVerified=taskSelectionVerified;
                      const restoreSelection = await invoke('save_workspace_settings',{
                        revision:allSelection.revision,workspace:reopenedSettings.workspace,selected:reopenedSettings.selected
                      });
                      const closeTaskDrawer = () => document.querySelector('.parameter-editor')?.closest('.n-drawer')
                        ?.querySelector('button[aria-label="close"]')?.click();
                      document.querySelector('button[aria-label="查看每日簽到"]')?.click();
                      await waitForUi(()=>!!document.querySelector('[role="dialog"] [role="switch"][aria-label="仅查询"]'));
                      const signUi = !!document.querySelector('[role="dialog"] [role="switch"][aria-label="仅查询"]');
                      const singleButton = [...document.querySelectorAll('[role="dialog"] button')].find(b => b.textContent.trim() === '单独执行');
                      check.taskRuntimeVerified = check.taskRuntimeVerified && signUi && !!singleButton && singleButton.disabled;
                      check.taskRuntimeDiagnostics.sign={ui:signUi,button:!!singleButton,disabled:singleButton?.disabled,
                        dialogs:[...document.querySelectorAll('.n-drawer')].map(node=>({text:node.textContent,
                          display:getComputedStyle(node).display,visibility:getComputedStyle(node).visibility}))};
                      closeTaskDrawer();
                      await waitForUi(()=>!document.querySelector('.n-drawer'));
                      document.querySelector('button[aria-label="查看背包"]')?.click();
                      await waitForUi(()=>!!document.querySelector('[role="dialog"] #param-bag-min_num'));
                      const bagUi = !!document.querySelector('[role="dialog"] #param-bag-min_num') &&
                        document.querySelector('[role="dialog"]')?.textContent.includes('查询范围');
                      const bagPlan = await invoke('inspect_plan',{keys:['bag','gapscan']});
                      const bagConfigured = await invoke('save_task_parameters',{revision:restoreSelection.revision,key:'bag',patch:{pages:2,min_num:2}});
                      check.taskRuntimeVerified = check.taskRuntimeVerified && bagUi && bagPlan.runnable &&
                        bagConfigured.params.bag.pages === 2 && bagConfigured.params.bag.min_num === 2;
                      check.taskRuntimeDiagnostics.bag={ui:bagUi,plan:bagPlan.runnable,configured:bagConfigured.params.bag};
                      closeTaskDrawer();
                      for(let attempt=0;attempt<40 && document.querySelector('.n-drawer');attempt++) {
                        await new Promise(resolve => setTimeout(resolve,25));
                      }
                      const rewardPage = {heading:document.querySelector('main h1')?.textContent,
                        rows:document.querySelectorAll('.task-row').length,
                        labels:[...document.querySelectorAll('button[aria-label]')].map(node=>node.getAttribute('aria-label'))
                          .filter(label=>label.includes('聖器') || label.includes('通關'))};
                      const hallowsButton = document.querySelector('button[aria-label="查看聖器"]');
                      hallowsButton?.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      hallowsButton?.click();
                      await new Promise(resolve => setTimeout(resolve,300));
                      const hallowsDialog = document.querySelector('[role="dialog"]');
                      const hallowsHost = document.querySelector('#param-hallows-max_claim')?.closest('.n-drawer');
                      const hallowsHeading = hallowsDialog?.querySelector('h1')?.textContent;
                      const hallowsLabels = [...(hallowsDialog?.querySelectorAll('[role="switch"]') || [])].map(node=>node.getAttribute('aria-label'));
                      const hallowsDrawers = [...document.querySelectorAll('.n-drawer')].map(node=>({
                        role:node.getAttribute('role'),display:getComputedStyle(node).display,
                        visibility:getComputedStyle(node).visibility,text:node.textContent.slice(0,350)}));
                      const hallowsUi = !!hallowsHost && getComputedStyle(hallowsHost).display !== 'none' &&
                        !!hallowsHost.querySelector('[role="switch"][aria-label="提交已完成任务"]') &&
                        !!hallowsHost.querySelector('[role="switch"][aria-label="只查看不操作"]');
                      const hallowsConfigured = await invoke('save_task_parameters',{revision:bagConfigured.revision,key:'hallows',patch:{submit:false,max_claim:0,dry_run:false}});
                      const hallowsReopened = await invoke('workspace_settings');
                      const rewardPlan = await invoke('inspect_plan',{keys:['dramabox','hallows']});
                      let invalidHallowsRejected = false;
                      try {await invoke('save_task_parameters',{revision:hallowsReopened.revision,key:'hallows',patch:{submit:true,max_claim:51,dry_run:false}});} catch (_) {invalidHallowsRejected=true;}
                      closeTaskDrawer();
                      for(let attempt=0;attempt<40 && document.querySelector('.n-drawer');attempt++) {
                        await new Promise(resolve => setTimeout(resolve,25));
                      }
                      const dramaButton = document.querySelector('button[aria-label="查看副本通關獎勵"]');
                      dramaButton?.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      dramaButton?.click();
                      await new Promise(resolve => setTimeout(resolve,300));
                      const dramaHost = [...document.querySelectorAll('.n-drawer')].find(node=>getComputedStyle(node).display!=='none');
                      const dramaUi = !!dramaHost?.querySelector('[role="switch"][aria-label="仅查询"]');
                      check.rewardDiagnostics = {hallowsUi,dramaUi,hallowsHeading,hallowsLabels,hallowsDrawers,rewardPage,
                        hallowsButtonPresent:!!hallowsButton,hallowsDisabled:hallowsButton?.disabled,
                        dramaButtonPresent:!!dramaButton,dramaDisabled:dramaButton?.disabled,
                        dramaHeading:document.querySelector('[role="dialog"] h1')?.textContent,
                        planRunnable:rewardPlan.runnable,invalidHallowsRejected,
                        configured:hallowsConfigured.params.hallows,reopened:hallowsReopened.params.hallows,
                        sameRevision:hallowsReopened.revision === hallowsConfigured.revision};
                      check.rewardParametersVerified = hallowsUi && dramaUi && rewardPlan.runnable && invalidHallowsRejected &&
                        hallowsConfigured.params.hallows.submit === false && hallowsConfigured.params.hallows.max_claim === 0 &&
                        hallowsReopened.params.hallows.submit === false && hallowsReopened.revision === hallowsConfigured.revision;
                      closeTaskDrawer();
                      const moduleChecks = [];
                      check.moduleDiagnostics = {rows:moduleChecks,phase:'begin',key:null};
                      let moduleSettings = await invoke('workspace_settings');
                      for (const key of ['7goal','7goallev','eliteclaim','vediolike','actdaily','actchest','pvp','homepet','ts','festival','orderact','giftcode','battlepass','donate']) {
                        check.moduleDiagnostics.key = key;
                        check.moduleDiagnostics.phase = 'open';
                        for(let attempt=0;attempt<40 && document.querySelector('.n-drawer');attempt++) {
                          await new Promise(resolve => setTimeout(resolve,25));
                        }
                        if (key === 'donate') {
                          [...document.querySelectorAll('nav button')].find(button=>button.title === '设置')?.click();
                          await waitForUi(()=>!!document.querySelector('button[aria-label="重新读取设置"]') &&
                            document.querySelector('[role="switch"][aria-label="紧凑列表"]')?.getAttribute('aria-checked') === 'false' &&
                            document.querySelector('[role="switch"][aria-label="断线自动重连"]')?.getAttribute('aria-checked') === 'false');
                          [...document.querySelectorAll('nav button')].find(button=>button.title === '任务中心')?.click();
                          await waitForUi(()=>!!document.querySelector(`button[aria-label="查看${tasks.find(task=>task.key === 'donate').name}"]`));
                        }
                        const task = tasks.find(row=>row.key === key);
                        const moduleButtons = [...document.querySelectorAll(`button[aria-label="查看${task.name}"]`)];
                        const moduleButton = key === 'actchest' ? moduleButtons.at(-1) : moduleButtons[0];
                        moduleButton?.scrollIntoView({block:'center'});
                        await new Promise(resolve=>requestAnimationFrame(resolve));
                        moduleButton?.click();
                        await new Promise(resolve=>setTimeout(resolve,180));
                        const editor = [...document.querySelectorAll('.n-drawer')].find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                        if (key === 'donate') {
                          await waitForUi(()=>!!editor?.querySelector('[role="switch"][aria-label="金币捐献（20000 金币）"]:not([aria-disabled="true"])'));
                        }
                        const numeric = key === 'vediolike' ? 'max_like' : key === 'homepet' ? 'max_events' : 'max_claim';
                        const numericFound = ['actdaily','actchest','pvp','ts','giftcode','donate'].includes(key) || !!editor?.querySelector(`#param-${key}-${numeric}`);
                        const switchFound = key === 'actdaily'
                          ? !!editor?.querySelector('[role="switch"][aria-label="领取已达标宝箱"]')
                          : key === 'pvp'
                            ? !!editor?.querySelector('[role="switch"][aria-label="每类最多挑战一场"]')
                          : key === 'homepet'
                            ? !!editor?.querySelector('[role="switch"][aria-label="领事件奖励"]')
                          : key === 'ts'
                            ? !!editor?.querySelector('[role="switch"][aria-label="仅查询"]')
                          : key === 'vediolike'
                            ? !!editor?.querySelector('[role="switch"][aria-label="收藏第一条"]')
                          : key === 'festival'
                            ? !!editor?.querySelector('[role="switch"][aria-label="只查看不操作"]')
                          : key === 'orderact'
                            ? !!editor?.querySelector('[role="switch"][aria-label="领取奖励"]') &&
                              !!editor?.querySelector('[role="switch"][aria-label="提交已完成任务"]')
                          : key === 'donate'
                            ? !!editor?.querySelector('[role="switch"][aria-label="金币捐献（20000 金币）"]') &&
                              !!editor?.querySelector('[role="switch"][aria-label="领捐献宝箱"]') &&
                              !!editor?.querySelector('[role="switch"][aria-label="只查看不操作"]')
                          : key === 'battlepass'
                            ? ['claim','meme_only','unlock_profitable','allow_meme_resources','dry_run']
                              .every(field=>!!editor?.querySelector(`label[for="param-battlepass-${field}"]`)?.parentElement.querySelector('[role="switch"]')) &&
                              !!editor?.querySelector('#param-battlepass-max_unlock_cost')
                            : !!editor?.querySelector('[role="switch"][aria-label="只查看不操作"]');
                        const patch = key === 'actdaily' ? {dry_run:true,claim_chest:false}
                          : key === 'actchest' ? {dry_run:true}
                          : key === 'pvp' ? {fight:false,dry_run:true}
                          : key === 'homepet' ? {claim:false,max_events:0,dry_run:false}
                          : key === 'ts' ? {dry_run:true}
                          : key === 'festival' ? {max_claim:200,dry_run:true}
                          : key === 'orderact' ? {claim:true,submit_tasks:false,max_claim:1,dry_run:true}
                          : key === 'giftcode' ? {codes:'NATIVE_FIXTURE_ONLY',codes_file:'',dry_run:true}
                          : key === 'donate' ? {do_donate:false,claim:false,dry_run:true}
                          : key === 'battlepass' ? {claim:false,meme_only:true,unlock_profitable:false,
                              allow_meme_resources:false,max_unlock_cost:0,max_claim:0,dry_run:false}
                          : key === 'vediolike' ? {like:true,collect:false,max_like:1,dry_run:true}
                          : key === 'eliteclaim' ? {claim:false,max_claim:0,dry_run:false}
                          : {max_claim:0,dry_run:false};
                        let donationState = null, donationQueryReadOnly = true;
                        if (key === 'donate') {
                          const before = await invoke('workspace_settings');
                          donationState = await invoke('donation_parameter_state',{revision:moduleSettings.revision});
                          const after = await invoke('workspace_settings');
                          donationQueryReadOnly = before.revision === after.revision &&
                            before.revision === moduleSettings.revision &&
                            donationState.revision === moduleSettings.revision &&
                            JSON.stringify(before.params.donate) === JSON.stringify(after.params.donate) &&
                            [donationState.doDonate,donationState.coinTypeEnabled,donationState.claim,donationState.dryRun]
                              .every(value=>typeof value === 'boolean');
                        }
                        check.moduleDiagnostics.phase = 'save';
                        let saved;
                        if (key === 'donate') {
                          for (const [label,wanted] of [['金币捐献（20000 金币）',false],['领捐献宝箱',false],['只查看不操作',true]]) {
                            const control = editor?.querySelector(`[role="switch"][aria-label="${label}"]`);
                            if (!control || control.getAttribute('aria-disabled') === 'true') throw 'Donation editor is not ready';
                            if (control.getAttribute('aria-checked') !== String(wanted)) control.click();
                          }
                          await new Promise(resolve=>requestAnimationFrame(resolve));
                          const saveButton = [...(editor?.querySelectorAll('button') || [])]
                            .find(button=>button.textContent.trim() === '保存参数');
                          if (!saveButton || saveButton.disabled) throw 'Donation parameter save is unavailable';
                          saveButton.click();
                          for(let attempt=0;attempt<40;attempt++) {
                            try {
                              saved = await invoke('workspace_settings');
                            } catch (error) {
                              // A real editor save owns a brief publication
                              // marker. Poll until that same save finishes.
                              if (String(error) !== 'Protected settings publication is unresolved; original evidence was retained') throw error;
                              await new Promise(resolve=>setTimeout(resolve,25));
                              continue;
                            }
                            if (saved.revision !== moduleSettings.revision) break;
                            await new Promise(resolve=>setTimeout(resolve,25));
                          }
                          if (!saved || saved.revision === moduleSettings.revision) throw 'Donation parameter save did not finish';
                        } else {
                          saved = await invoke('save_task_parameters',{revision:moduleSettings.revision,key,patch});
                        }
                        moduleSettings = await invoke('workspace_settings');
                        if (key === 'battlepass') {
                          try {await invoke('save_task_parameters',{revision:moduleSettings.revision,
                            key,patch:{max_claim:51}});} catch (_) {passInvalidLimitRejected=true;}
                          const passReopened = await invoke('workspace_settings');
                          const unchanged = passReopened.revision === moduleSettings.revision &&
                            JSON.stringify(passReopened.params.battlepass) === JSON.stringify(saved.params.battlepass);
                          if (!passInvalidLimitRejected || !unchanged) throw 'Pass invalid limit changed saved settings';
                          check.taskRuntimeDiagnostics.battlepass = {
                            options:passReopened.params.battlepass,invalidLimitRejected:passInvalidLimitRejected,
                            rejectedWriteUnchanged:unchanged,disconnected:!(await invoke('login_snapshot')).connected,
                          };
                        }
                        const donationReopened = key === 'donate'
                          ? await invoke('donation_parameter_state',{revision:moduleSettings.revision}) : null;
                        let donationUiReopened = true;
                        if (key === 'donate') {
                          closeTaskDrawer();
                          const closed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                          if (closed) moduleButton?.click();
                          donationUiReopened = closed && await waitForUi(()=>{
                            const reopenedEditor = [...document.querySelectorAll('.n-drawer')]
                              .find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                            const checked = label=>reopenedEditor?.querySelector(`[role="switch"][aria-label="${label}"]`)?.getAttribute('aria-checked');
                            return checked('金币捐献（20000 金币）') === 'false' &&
                              checked('领捐献宝箱') === 'false' && checked('只查看不操作') === 'true';
                          });
                        }
                        const donationVerified = key !== 'donate' || donationQueryReadOnly &&
                          donationUiReopened &&
                          donationReopened.revision === saved.revision &&
                          donationReopened.doDonate === false && donationReopened.claim === false &&
                          donationReopened.dryRun === true &&
                          donationReopened.coinTypeEnabled === donationState.coinTypeEnabled;
                        moduleChecks.push({key,ui:!!editor && numericFound && switchFound,
                          persisted:JSON.stringify(moduleSettings.params[key]) === JSON.stringify(saved.params[key]) && donationVerified,
                          revision:moduleSettings.revision === saved.revision,
                          donationQueryReadOnly,donationState,donationReopened,donationUiReopened,donationVerified});
                        closeTaskDrawer();
                      }
                      check.moduleDiagnostics.key = 'date';
                      check.moduleDiagnostics.phase = 'date-open';
                      if (!await waitForUi(()=>!document.querySelector('.n-drawer'))) throw 'Previous date drawer did not close';
                      const dateTask = tasks.find(row=>row.key === 'date');
                      const dateButton = document.querySelector(`button[aria-label="查看${dateTask.name}"]`);
                      if (!dateButton) throw 'Canonical date editor is unavailable';
                      dateButton.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      dateButton.click();
                      const dateEditor = () => [...document.querySelectorAll('.n-drawer')]
                        .find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                      const dateInput = () => {
                        const host = dateEditor()?.querySelector('#param-date-times');
                        return host instanceof HTMLInputElement ? host : host?.querySelector('input');
                      };
                      const dateSwitch = label=>dateEditor()?.querySelector(`[role="switch"][aria-label="${label}"]`);
                      const dateReady = await waitForUi(()=>!!dateInput() &&
                        !!dateSwitch('使用「跳过」按钮（会少拿钻石）') && !!dateSwitch('只查看不领取'));
                      if (!dateReady) throw 'Date parameter controls did not appear';
                      const dateBefore = await invoke('workspace_settings');
                      const dateExpected = {...dateBefore.params.date,times:0,skip:false,dry_run:false};
                      const dateHiddenProjectionExcluded = !Object.hasOwn(dateBefore.params.date,'tiers') &&
                        !Object.hasOwn(dateBefore.params.date,'opaque') &&
                        !dateEditor()?.querySelector('#param-date-tiers') &&
                        !dateEditor()?.querySelector('#param-date-opaque');
                      const dateNumber = dateInput();
                      dateNumber.focus();
                      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(dateNumber,'0');
                      dateNumber.dispatchEvent(new Event('input',{bubbles:true}));
                      dateNumber.dispatchEvent(new Event('change',{bubbles:true}));
                      dateNumber.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
                      dateNumber.blur();
                      for (const label of ['使用「跳过」按钮（会少拿钻石）','只查看不领取']) {
                        const control = dateSwitch(label);
                        if (!control || control.getAttribute('aria-disabled') === 'true') throw 'Date switch is disabled';
                        if (control.getAttribute('aria-checked') !== 'true') control.click();
                        if (!await waitForUi(()=>dateSwitch(label)?.getAttribute('aria-checked') === 'true')) throw 'Date switch did not turn on';
                        dateSwitch(label).click();
                        if (!await waitForUi(()=>dateSwitch(label)?.getAttribute('aria-checked') === 'false')) throw 'Date switch did not preserve false';
                      }
                      const dateDraft = await invoke('workspace_settings');
                      const dateDraftUnchanged = dateDraft.revision === dateBefore.revision &&
                        JSON.stringify(dateDraft.params.date) === JSON.stringify(dateBefore.params.date);
                      check.moduleDiagnostics.phase = 'date-save';
                      const dateSave = [...dateEditor().querySelectorAll('button')]
                        .find(button=>button.textContent.trim() === '保存参数');
                      if (!dateSave || dateSave.disabled) throw 'Date UI save is unavailable';
                      dateSave.click();
                      let dateSaved = dateBefore;
                      for(let attempt=0;attempt<40;attempt++) {
                        try {
                          dateSaved = await invoke('workspace_settings');
                        } catch (error) {
                          if (String(error) !== 'Protected settings publication is unresolved; original evidence was retained') throw error;
                          await new Promise(resolve=>setTimeout(resolve,25));
                          continue;
                        }
                        if (dateSaved.revision !== dateBefore.revision) break;
                        await new Promise(resolve=>setTimeout(resolve,25));
                      }
                      const dateSavedByUi = dateSaved.revision !== dateBefore.revision &&
                        JSON.stringify(dateSaved.params.date) === JSON.stringify(dateExpected);
                      check.moduleDiagnostics.dateSave = {expected:dateExpected,saved:dateSaved.params.date,
                        changedRevision:dateSaved.revision !== dateBefore.revision,input:dateInput()?.value,
                        error:dateEditor()?.querySelector('[role="alert"]')?.textContent};
                      if (!dateSavedByUi) throw 'Date UI save did not preserve zero and false';
                      let dateStaleRejected = false, dateHiddenPatchRejected = false;
                      let dateStaleCallRejected = false, dateStaleErrorText = null, dateStaleErrorType = null;
                      try {await invoke('save_task_parameters',{revision:dateBefore.revision,key:'date',patch:{times:1}});}
                      catch (error) {
                        dateStaleCallRejected = true;
                        dateStaleErrorType = typeof error;
                        dateStaleErrorText = String(error);
                        dateStaleRejected = dateStaleCallRejected && typeof error === 'string' &&
                          error === '设置已被其他操作修改，请刷新后重试';
                      }
                      try {await invoke('save_task_parameters',{revision:dateSaved.revision,key:'date',
                        patch:{times:1,tiers:[{id:'native-hidden-injection',plot:104,times:1}],opaque:{injected:true}}});}
                      catch (_) {dateHiddenPatchRejected=true;}
                      moduleSettings = await invoke('workspace_settings');
                      const dateRejectedWritesUnchanged = moduleSettings.revision === dateSaved.revision &&
                        JSON.stringify(moduleSettings.params.date) === JSON.stringify(dateExpected);
                      closeTaskDrawer();
                      const dateClosed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                      if (dateClosed) dateButton.click();
                      const dateUiReopened = dateClosed && await waitForUi(()=>dateInput()?.value === '0' &&
                        dateSwitch('使用「跳过」按钮（会少拿钻石）')?.getAttribute('aria-checked') === 'false' &&
                        dateSwitch('只查看不领取')?.getAttribute('aria-checked') === 'false');
                      const dateReopened = await invoke('workspace_settings');
                      const dateReadOnlyRuntime = !(await invoke('login_snapshot')).connected;
                      const dateVerified = dateReady && dateDraftUnchanged && dateSavedByUi &&
                        dateStaleRejected && dateHiddenProjectionExcluded && dateHiddenPatchRejected &&
                        dateRejectedWritesUnchanged && dateUiReopened && dateReadOnlyRuntime &&
                        dateReopened.revision === dateSaved.revision &&
                        JSON.stringify(dateReopened.params.date) === JSON.stringify(dateExpected);
                      moduleChecks.push({key:'date',ui:dateReady && dateUiReopened,
                        persisted:dateVerified,revision:dateReopened.revision === dateSaved.revision,
                        dateDraftUnchanged,dateSavedByUi,dateStaleRejected,
                        dateStaleCallRejected,dateStaleErrorText,dateStaleErrorType,dateHiddenProjectionExcluded,
                        dateHiddenPatchRejected,dateRejectedWritesUnchanged,dateUiReopened,dateReadOnlyRuntime,
                        dateZeroFalsePreserved:dateReopened.params.date.times === 0 &&
                          dateReopened.params.date.skip === false && dateReopened.params.date.dry_run === false,
                        dateVerified});
                      moduleSettings = dateReopened;
                      closeTaskDrawer();
                      if (!await waitForUi(()=>!document.querySelector('.n-drawer'))) throw 'Previous quick battle drawer did not close';
                      const quick39Task = tasks.find(row=>row.key === 'fastcombat');
                      const quick39Button = document.querySelector(`button[aria-label="\u67e5\u770b${quick39Task.name}"]`);
                      if (!quick39Button) throw 'Canonical quick battle editor is unavailable';
                      quick39Button.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      quick39Button.click();
                      const quick39Editor = () => [...document.querySelectorAll('.n-drawer')]
                        .find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                      const quick39Input = () => {
                        const host = quick39Editor()?.querySelector('#param-fastcombat-times');
                        return host instanceof HTMLInputElement ? host : host?.querySelector('input');
                      };
                      const quick39Switch = field => quick39Editor()
                        ?.querySelector(`label[for="param-fastcombat-${field}"]`)?.parentElement.querySelector('[role="switch"]');
                      const quick39Ready = await waitForUi(()=>!!quick39Input() &&
                        !!quick39Switch('stop_on_empty') && !!quick39Switch('buy_50'));
                      if (!quick39Ready) throw 'Quick battle parameter controls did not appear';
                      const quick39Before = await invoke('workspace_settings');
                      const quick39Defaults = quick39Before.params.fastcombat.times === 5 &&
                        quick39Before.params.fastcombat.stop_on_empty === true &&
                        quick39Before.params.fastcombat.buy_50 === false &&
                        quick39Switch('buy_50')?.getAttribute('aria-checked') === 'false';
                      const quick39HiddenExcluded = !Object.hasOwn(quick39Before.params.fastcombat,'dry_run') &&
                        !quick39Editor()?.querySelector('label[for="param-fastcombat-dry_run"]');
                      const quick39Number = value => {
                        const control = quick39Input();
                        control.focus();
                        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(control,String(value));
                        control.dispatchEvent(new Event('input',{bubbles:true}));
                        control.dispatchEvent(new Event('change',{bubbles:true}));
                        control.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
                        control.blur();
                      };
                      const quick39Toggle = async (field,wanted) => {
                        const control = quick39Switch(field);
                        if (!control || control.getAttribute('aria-disabled') === 'true') throw 'Quick battle switch is disabled';
                        if (control.getAttribute('aria-checked') !== String(wanted)) control.click();
                        if (!await waitForUi(()=>quick39Switch(field)?.getAttribute('aria-checked') === String(wanted)))
                          throw 'Quick battle switch did not update';
                      };
                      const quick39Save = async before => {
                        const button = quick39Editor()?.querySelector('.parameter-actions button[type="submit"]');
                        if (!button || button.disabled) throw 'Quick battle UI save is unavailable';
                        button.click();
                        for (let attempt=0;attempt<40;attempt++) {
                          try {
                            const saved = await invoke('workspace_settings');
                            if (saved.revision !== before.revision) return saved;
                          } catch (error) {
                            if (String(error) !== 'Protected settings publication is unresolved; original evidence was retained') throw error;
                          }
                          await new Promise(resolve=>setTimeout(resolve,25));
                        }
                        throw 'Quick battle UI save did not finish';
                      };
                      quick39Number(0);
                      await quick39Toggle('stop_on_empty',false);
                      await quick39Toggle('buy_50',false);
                      const quick39Draft = await invoke('workspace_settings');
                      const quick39DraftUnchanged = quick39Draft.revision === quick39Before.revision &&
                        JSON.stringify(quick39Draft.params.fastcombat) === JSON.stringify(quick39Before.params.fastcombat);
                      const quick39Zero = await quick39Save(quick39Before);
                      const quick39ZeroExpected = {...quick39Before.params.fastcombat,times:0,stop_on_empty:false,buy_50:false};
                      const quick39ZeroSaved = JSON.stringify(quick39Zero.params.fastcombat) === JSON.stringify(quick39ZeroExpected);
                      let quick39StaleRejected = false;
                      try {await invoke('save_task_parameters',{revision:quick39Before.revision,key:'fastcombat',patch:{times:1}});}
                      catch (_) {quick39StaleRejected=true;}
                      let quick39InvalidRejected = 0;
                      for (const patch of [{times:12},{times:true},{dry_run:false}]) {
                        try {await invoke('save_task_parameters',{revision:quick39Zero.revision,key:'fastcombat',patch});}
                        catch (_) {quick39InvalidRejected++;}
                      }
                      const quick39AfterRejects = await invoke('workspace_settings');
                      const quick39RejectedWritesUnchanged = quick39AfterRejects.revision === quick39Zero.revision &&
                        JSON.stringify(quick39AfterRejects.params.fastcombat) === JSON.stringify(quick39ZeroExpected);
                      closeTaskDrawer();
                      const quick39Closed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                      if (quick39Closed) quick39Button.click();
                      const quick39ZeroReopened = quick39Closed && await waitForUi(()=>quick39Input()?.value === '0' &&
                        quick39Switch('stop_on_empty')?.getAttribute('aria-checked') === 'false' &&
                        quick39Switch('buy_50')?.getAttribute('aria-checked') === 'false');
                      if (!quick39ZeroReopened) throw 'Quick battle zero/false did not reopen';
                      quick39Number(3);
                      await quick39Toggle('buy_50',true);
                      const quick39Positive = await quick39Save(quick39Zero);
                      const quick39PositiveExpected = {...quick39ZeroExpected,times:3,buy_50:true};
                      const quick39PositiveSaved = JSON.stringify(quick39Positive.params.fastcombat) === JSON.stringify(quick39PositiveExpected);
                      closeTaskDrawer();
                      const quick39PositiveClosed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                      if (quick39PositiveClosed) quick39Button.click();
                      const quick39PositiveReopened = quick39PositiveClosed && await waitForUi(()=>quick39Input()?.value === '3' &&
                        quick39Switch('stop_on_empty')?.getAttribute('aria-checked') === 'false' &&
                        quick39Switch('buy_50')?.getAttribute('aria-checked') === 'true');
                      moduleSettings = await invoke('workspace_settings');
                      const quick39Plan = await invoke('inspect_plan',{keys:['resources','fastcombat','date']});
                      const quick39Disconnected = !(await invoke('login_snapshot')).connected;
                      const quick39Verified = quick39Defaults && quick39Ready && quick39HiddenExcluded &&
                        quick39DraftUnchanged && quick39ZeroSaved && quick39StaleRejected &&
                        quick39InvalidRejected === 3 && quick39RejectedWritesUnchanged &&
                        quick39ZeroReopened && quick39PositiveSaved && quick39PositiveReopened &&
                        moduleSettings.revision === quick39Positive.revision &&
                        JSON.stringify(moduleSettings.params.fastcombat) === JSON.stringify(quick39PositiveExpected) &&
                        quick39Plan.runnable && quick39Disconnected;
                      check.taskRuntimeDiagnostics.quickbattle = {
                        defaults:quick39Defaults,ready:quick39Ready,hiddenExcluded:quick39HiddenExcluded,
                        draftUnchanged:quick39DraftUnchanged,zeroSaved:quick39ZeroSaved,staleRejected:quick39StaleRejected,
                        invalidRejected:quick39InvalidRejected,rejectedWritesUnchanged:quick39RejectedWritesUnchanged,
                        zeroReopened:quick39ZeroReopened,positiveSaved:quick39PositiveSaved,
                        positiveReopened:quick39PositiveReopened,disconnected:quick39Disconnected,
                        planRunnable:quick39Plan.runnable,passed:quick39Verified,
                      };
                      check.taskRuntimeVerified = check.taskRuntimeVerified && quick39Verified;
                      closeTaskDrawer();
                      if (!await waitForUi(()=>!document.querySelector('.n-drawer'))) throw 'Previous dispatch drawer did not close';
                      const dispatchTask = tasks.find(row=>row.key === 'dispatch');
                      const dispatchButton = document.querySelector(`button[aria-label="查看${dispatchTask.name}"]`);
                      if (!dispatchButton) throw 'Canonical dispatch editor is unavailable';
                      dispatchButton.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      dispatchButton.click();
                      const dispatchEditor = () => [...document.querySelectorAll('.n-drawer')]
                        .find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                      const dispatchNumber = () => {
                        const host = dispatchEditor()?.querySelector('#param-dispatch-max_orders');
                        return host instanceof HTMLInputElement ? host : host?.querySelector('input');
                      };
                      const dispatchSwitch = field => dispatchEditor()
                        ?.querySelector(`label[for="param-dispatch-${field}"]`)?.parentElement.querySelector('[role="switch"]');
                      const dispatchReady = await waitForUi(()=>!!dispatchNumber() &&
                        ['claim_only','auto_refresh','unlimited','claim_first','dry_run']
                          .every(field=>!!dispatchSwitch(field)));
                      if (!dispatchReady) throw 'Dispatch parameter controls did not appear';
                      const dispatchBefore = await invoke('workspace_settings');
                      const dispatchExpected = {...dispatchBefore.params.dispatch,max_orders:0,
                        claim_only:true,auto_refresh:false,unlimited:false,claim_first:false,dry_run:false};
                      const dispatchControl = dispatchNumber();
                      dispatchControl.focus();
                      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(dispatchControl,'0');
                      dispatchControl.dispatchEvent(new Event('input',{bubbles:true}));
                      dispatchControl.dispatchEvent(new Event('change',{bubbles:true}));
                      dispatchControl.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
                      dispatchControl.blur();
                      for (const [field,wanted] of Object.entries({claim_only:true,auto_refresh:false,
                        unlimited:false,claim_first:false,dry_run:false})) {
                        const control = dispatchSwitch(field);
                        if (!control || control.getAttribute('aria-disabled') === 'true') throw 'Dispatch switch is disabled';
                        if (control.getAttribute('aria-checked') !== String(wanted)) control.click();
                        if (!await waitForUi(()=>dispatchSwitch(field)?.getAttribute('aria-checked') === String(wanted)))
                          throw 'Dispatch switch did not update';
                      }
                      const dispatchDraft = await invoke('workspace_settings');
                      const dispatchDraftUnchanged = dispatchDraft.revision === dispatchBefore.revision;
                      const dispatchSave = dispatchEditor()?.querySelector('.parameter-actions button[type="submit"]');
                      if (!dispatchSave || dispatchSave.disabled) throw 'Dispatch UI save unavailable';
                      dispatchSave.click();
                      let dispatchSaved = dispatchBefore;
                      for (let attempt=0;attempt<40;attempt++) {
                        try {
                          dispatchSaved = await invoke('workspace_settings');
                          if (dispatchSaved.revision !== dispatchBefore.revision) break;
                        } catch (error) {
                          if (String(error) !== 'Protected settings publication is unresolved; original evidence was retained') throw error;
                        }
                        await new Promise(resolve=>setTimeout(resolve,25));
                      }
                      let dispatchStaleRejected = false, dispatchInvalidRejected = false;
                      try {await invoke('save_task_parameters',{revision:dispatchBefore.revision,key:'dispatch',patch:{max_orders:1}});}
                      catch (_) {dispatchStaleRejected=true;}
                      try {await invoke('save_task_parameters',{revision:dispatchSaved.revision,key:'dispatch',patch:{max_orders:true}});}
                      catch (_) {dispatchInvalidRejected=true;}
                      const dispatchAfterRejects = await invoke('workspace_settings');
                      closeTaskDrawer();
                      const dispatchClosed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                      if (dispatchClosed) dispatchButton.click();
                      const dispatchReopened = dispatchClosed && await waitForUi(()=>dispatchNumber()?.value === '0' &&
                        dispatchSwitch('claim_only')?.getAttribute('aria-checked') === 'true' &&
                        ['auto_refresh','unlimited','claim_first','dry_run'].every(field=>
                          dispatchSwitch(field)?.getAttribute('aria-checked') === 'false'));
                      const dispatchVerified = dispatchReady && dispatchDraftUnchanged &&
                        dispatchSaved.revision !== dispatchBefore.revision &&
                        JSON.stringify(dispatchSaved.params.dispatch) === JSON.stringify(dispatchExpected) &&
                        dispatchAfterRejects.revision === dispatchSaved.revision &&
                        JSON.stringify(dispatchAfterRejects.params.dispatch) === JSON.stringify(dispatchExpected) &&
                        dispatchStaleRejected && dispatchInvalidRejected && dispatchReopened &&
                        !(await invoke('login_snapshot')).connected;
                      check.taskRuntimeDiagnostics.dispatch = {ready:dispatchReady,draftUnchanged:dispatchDraftUnchanged,
                        staleRejected:dispatchStaleRejected,invalidRejected:dispatchInvalidRejected,
                        reopened:dispatchReopened,passed:dispatchVerified,
                        expected:dispatchExpected,saved:dispatchSaved.params.dispatch,
                        afterRejects:dispatchAfterRejects.params.dispatch,
                        reopenedValue:dispatchNumber()?.value,
                        reopenedSwitches:Object.fromEntries(['claim_only','auto_refresh','unlimited','claim_first','dry_run']
                          .map(field=>[field,dispatchSwitch(field)?.getAttribute('aria-checked')]))};
                      check.taskRuntimeVerified = check.taskRuntimeVerified && dispatchVerified;
                      moduleSettings = dispatchAfterRejects;
                      closeTaskDrawer();
                      if (!await waitForUi(()=>!document.querySelector('.n-drawer'))) throw 'Previous daily dungeon drawer did not close';
                      const stonedunTask = tasks.find(row=>row.key === 'stonedun');
                      const stonedunButton = document.querySelector(`button[aria-label="查看${stonedunTask.name}"]`);
                      if (!stonedunButton) throw 'Canonical daily dungeon editor is unavailable';
                      stonedunButton.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      stonedunButton.click();
                      const stonedunEditor = () => [...document.querySelectorAll('.n-drawer')]
                        .find(node=>getComputedStyle(node).display!=='none')?.querySelector('.parameter-editor');
                      const stonedunNumber = () => {
                        const host = stonedunEditor()?.querySelector('#param-stonedun-max_sweep');
                        return host instanceof HTMLInputElement ? host : host?.querySelector('input');
                      };
                      const stonedunSwitch = field => stonedunEditor()
                        ?.querySelector(`label[for="param-stonedun-${field}"]`)?.parentElement.querySelector('[role="switch"]');
                      const stonedunFields = ['star_full','clear_free','sweep','do_challenge','dry_run'];
                      const stonedunReady = await waitForUi(()=>!!stonedunNumber() &&
                        !!stonedunEditor()?.querySelector('#param-stonedun-dun_id') &&
                        stonedunFields.every(field=>!!stonedunSwitch(field)));
                      if (!stonedunReady) throw 'Daily dungeon parameter controls did not appear';
                      const stonedunBefore = await invoke('workspace_settings');
                      const stonedunExpected = {...stonedunBefore.params.stonedun,max_sweep:0,
                        star_full:false,clear_free:false,sweep:false,do_challenge:false,dry_run:false};
                      const stonedunControl = stonedunNumber();
                      stonedunControl.focus();
                      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(stonedunControl,'0');
                      stonedunControl.dispatchEvent(new Event('input',{bubbles:true}));
                      stonedunControl.dispatchEvent(new Event('change',{bubbles:true}));
                      stonedunControl.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
                      stonedunControl.blur();
                      for (const field of stonedunFields) {
                        const control = stonedunSwitch(field);
                        if (!control || control.getAttribute('aria-disabled') === 'true') throw 'Daily dungeon switch is disabled';
                        if (control.getAttribute('aria-checked') !== 'false') control.click();
                        if (!await waitForUi(()=>stonedunSwitch(field)?.getAttribute('aria-checked') === 'false'))
                          throw 'Daily dungeon switch did not preserve false';
                      }
                      const stonedunDraft = await invoke('workspace_settings');
                      const stonedunDraftUnchanged = stonedunDraft.revision === stonedunBefore.revision &&
                        JSON.stringify(stonedunDraft.params.stonedun) === JSON.stringify(stonedunBefore.params.stonedun);
                      const stonedunSave = stonedunEditor()?.querySelector('.parameter-actions button[type="submit"]');
                      if (!stonedunSave || stonedunSave.disabled) throw 'Daily dungeon UI save unavailable';
                      stonedunSave.click();
                      let stonedunSaved = stonedunBefore;
                      for (let attempt=0;attempt<40;attempt++) {
                        try {
                          stonedunSaved = await invoke('workspace_settings');
                          if (stonedunSaved.revision !== stonedunBefore.revision) break;
                        } catch (error) {
                          if (String(error) !== 'Protected settings publication is unresolved; original evidence was retained') throw error;
                        }
                        await new Promise(resolve=>setTimeout(resolve,25));
                      }
                      let stonedunStaleRejected = false, stonedunInvalidRejected = 0;
                      try {await invoke('save_task_parameters',{revision:stonedunBefore.revision,key:'stonedun',patch:{max_sweep:1}});}
                      catch (_) {stonedunStaleRejected=true;}
                      for (const patch of [{max_sweep:13},{max_sweep:true},{dun_id:2}]) {
                        try {await invoke('save_task_parameters',{revision:stonedunSaved.revision,key:'stonedun',patch});}
                        catch (_) {stonedunInvalidRejected++;}
                      }
                      const stonedunAfterRejects = await invoke('workspace_settings');
                      closeTaskDrawer();
                      const stonedunClosed = await waitForUi(()=>!document.querySelector('.n-drawer'));
                      if (stonedunClosed) stonedunButton.click();
                      const stonedunReopened = stonedunClosed && await waitForUi(()=>stonedunNumber()?.value === '0' &&
                        stonedunFields.every(field=>stonedunSwitch(field)?.getAttribute('aria-checked') === 'false'));
                      const stonedunVerified = stonedunReady && stonedunDraftUnchanged &&
                        stonedunSaved.revision !== stonedunBefore.revision &&
                        JSON.stringify(stonedunSaved.params.stonedun) === JSON.stringify(stonedunExpected) &&
                        stonedunAfterRejects.revision === stonedunSaved.revision &&
                        JSON.stringify(stonedunAfterRejects.params.stonedun) === JSON.stringify(stonedunExpected) &&
                        stonedunStaleRejected && stonedunInvalidRejected === 3 && stonedunReopened &&
                        stonedunPlan.runnable && stonedunWithoutSessionRejected && !(await invoke('login_snapshot')).connected;
                      check.taskRuntimeDiagnostics.stonedun = {ready:stonedunReady,draftUnchanged:stonedunDraftUnchanged,
                        staleRejected:stonedunStaleRejected,invalidRejected:stonedunInvalidRejected,
                        reopened:stonedunReopened,passed:stonedunVerified,expected:stonedunExpected,
                        saved:stonedunSaved.params.stonedun,afterRejects:stonedunAfterRejects.params.stonedun};
                      check.taskRuntimeVerified = check.taskRuntimeVerified && stonedunVerified;
                      moduleChecks.push({key:'stonedun',ui:stonedunReady && stonedunReopened,
                        persisted:stonedunVerified,revision:stonedunAfterRejects.revision === stonedunSaved.revision});
                      moduleSettings = stonedunAfterRejects;
                      closeTaskDrawer();
                      const modulePlan = await invoke('inspect_plan',{keys:moduleChecks.map(row=>row.key)});
                      let invalidReplayRejected = false, invalidPvpRejected = false, invalidPetRejected = false, invalidThemeRejected = false,
                        invalidFestivalRejected = false, invalidOrderRejected = false, invalidGiftRejected = false;
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'vediolike',patch:{like:true,collect:false,max_like:21,dry_run:false}});} catch (_) {invalidReplayRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'pvp',patch:{fight:'yes',dry_run:false}});} catch (_) {invalidPvpRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'homepet',patch:{claim:true,max_events:51,dry_run:false}});} catch (_) {invalidPetRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'ts',patch:{dry_run:1}});} catch (_) {invalidThemeRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'festival',patch:{max_claim:201,dry_run:true}});} catch (_) {invalidFestivalRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'orderact',patch:{claim:true,submit_tasks:1,max_claim:1,dry_run:true}});} catch (_) {invalidOrderRejected=true;}
                      try {await invoke('save_task_parameters',{revision:moduleSettings.revision,key:'giftcode',patch:{codes:'NATIVE_FIXTURE_ONLY',codes_file:'',dry_run:'true'}});} catch (_) {invalidGiftRejected=true;}
                      check.moduleDiagnostics = {rows:moduleChecks,plan:modulePlan.runnable,invalidReplayRejected,invalidPvpRejected,invalidPetRejected,invalidThemeRejected,
                        invalidFestivalRejected,invalidOrderRejected,invalidGiftRejected};
                      check.moduleParametersVerified = moduleChecks.length === 16 && moduleChecks.every(row=>row.ui && row.persisted && row.revision) &&
                        passInvalidLimitRejected &&
                        modulePlan.runnable && invalidReplayRejected && invalidPvpRejected && invalidPetRejected && invalidThemeRejected &&
                        invalidFestivalRejected && invalidOrderRejected && invalidGiftRejected;
                      for(let attempt=0;attempt<40 && document.querySelector('.n-drawer');attempt++) {
                        await new Promise(resolve => setTimeout(resolve,25));
                      }
                      [...document.querySelectorAll('nav button')].find(b => b.title === '设置')?.click();
                      await new Promise(resolve=>setTimeout(resolve,180));
                      [...document.querySelectorAll('nav button')].find(b => b.title === '任务中心')?.click();
                      await new Promise(resolve=>setTimeout(resolve,120));
                      const giftTask = tasks.find(row=>row.key === 'giftcode');
                      const giftButton = document.querySelector(`button[aria-label="查看${giftTask.name}"]`);
                      giftButton?.scrollIntoView({block:'center'});
                      await new Promise(resolve=>requestAnimationFrame(resolve));
                      giftButton?.click();
                      await new Promise(resolve=>setTimeout(resolve,180));
                      const giftPreview = document.querySelector('.gift-code-preview');
                      const giftPreviewButton = [...(giftPreview?.querySelectorAll('button') || [])].find(node=>node.textContent.trim()==='预览清单');
                      const giftPlan = await invoke('inspect_plan',{keys:['giftcode']});
                      let staleGiftRejected = false;
                      try {await invoke('preview_gift_codes',{revision:null});} catch (error) {
                        staleGiftRejected = String(error).includes('任务参数已变化');
                      }
                      giftPreviewButton?.click();
                      for(let attempt=0;attempt<40 && !giftPreview?.querySelector('[role="alert"]');attempt++) {
                        await new Promise(resolve=>setTimeout(resolve,25));
                      }
                      check.moduleDiagnostics.giftPreview = {
                        panel:!!giftPreview,button:!!giftPreviewButton,buttonDisabled:giftPreviewButton?.disabled,
                        taskRunnable:giftPlan.runnable,staleGiftRejected,
                        sourceError:giftPreview?.querySelector('[role="alert"]')?.textContent,
                        hasCodeList:!!document.querySelector('.gift-code-list'),
                      };
                      check.giftCodePreviewVerified = !!giftPreview && !!giftPreviewButton && giftPlan.runnable && staleGiftRejected &&
                        giftPreview.querySelector('[role="alert"]')?.textContent.includes('请先导入旧版设置') &&
                        !document.querySelector('.gift-code-list') && !(await invoke('login_snapshot')).connected;
                      closeTaskDrawer();
                      await waitForUi(()=>!document.querySelector('.n-drawer'));
                      [...document.querySelectorAll('nav button')].find(b => b.title === '执行记录')?.click();
                      await waitForUi(()=>!!document.querySelector('.execution-history'));
                      const history = await invoke('execution_history',{query:{offset:0,limit:20,role:'',issuesOnly:false}});
                      check.taskRuntimeVerified = check.taskRuntimeVerified && history.total === 0 &&
                        Array.isArray(history.rows) && !!document.querySelector('.execution-history');
                      check.taskRuntimeDiagnostics.history={total:history.total,rows:Array.isArray(history.rows),
                        ui:!!document.querySelector('.execution-history')};
                      const legacySettingsBefore = await invoke('workspace_settings');
                      const legacyPage = await invoke('legacy_execution_history',{query:{
                        offset:0,limit:20,label:'',dateFrom:'',dateTo:'',issuesOnly:false}});
                      let legacyDetailRefused=false;
                      try {
                        await invoke('legacy_execution_history_record',{
                          source:'../task_params.json',revision:legacyPage.sourceRevision});
                      } catch (_) { legacyDetailRefused=true; }
                      [...document.querySelectorAll('.history-view-switch button')]
                        .find(button=>button.textContent.trim()==='旧版记录')?.click();
                      const legacyMounted=await waitForUi(()=>!!document.querySelector('.legacy-history'));
                      const legacyEmpty=await waitForUi(()=>document.querySelector('.legacy-empty')
                        ?.textContent.includes('未找到旧版历史'));
                      const legacyNativeUi=legacyMounted && legacyEmpty &&
                        !document.querySelector('button[aria-label="刷新旧版执行历史"]')?.disabled &&
                        document.querySelector('button[aria-label="上一批旧版记录"]')?.disabled &&
                        document.querySelector('button[aria-label="下一批旧版记录"]')?.disabled &&
                        ![...document.querySelectorAll('button')]
                          .some(button=>button.textContent.trim()==='清空本次记录');
                      const legacySettingsAfter = await invoke('workspace_settings');
                      const legacyVerified=legacyPage.available===false && legacyPage.rows.length===0 &&
                        legacyPage.scanned===0 && legacyPage.matched===0 && legacyPage.complete===true &&
                        legacyPage.nextOffset===null &&
                        legacyPage.sourceRevision===legacySettingsBefore.revision &&
                        legacyDetailRefused && legacyNativeUi &&
                        JSON.stringify(legacySettingsBefore)===JSON.stringify(legacySettingsAfter);
                      check.taskRuntimeDiagnostics.legacyHistory={
                        passed:legacyVerified,available:legacyPage.available,rows:legacyPage.rows.length,
                        revisionBound:legacyPage.sourceRevision===legacySettingsBefore.revision,
                        detailRefused:legacyDetailRefused,mounted:legacyMounted,empty:legacyEmpty,
                        nativeUi:legacyNativeUi,settingsUnchanged:
                          JSON.stringify(legacySettingsBefore)===JSON.stringify(legacySettingsAfter)};
                      check.taskRuntimeVerified=check.taskRuntimeVerified && legacyVerified;
                      [...document.querySelectorAll('.history-view-switch button')]
                        .find(button=>button.textContent.trim()==='任务历史')?.click();
                      check.taskRuntimeVerified=check.taskRuntimeVerified &&
                        await waitForUi(()=>!!document.querySelector('.execution-history') &&
                          !document.querySelector('.legacy-history'));
                      const starSettingsBefore=await invoke('workspace_settings');
                      const starAccountsBefore=await invoke('saved_accounts');
                      const starSessionBefore=await invoke('login_snapshot');
                      const findStarEntry=()=>[...document.querySelectorAll('.heading-actions button')]
                        .find(button=>button.textContent.trim()==='星神穿戴');
                      const overviewNav=[...document.querySelectorAll('nav button')]
                        .find(button=>button.title==='概览');
                      const hiddenInitially=!findStarEntry();
                      for(let click=0;click<9;click++)overviewNav?.click();
                      await new Promise(resolve=>requestAnimationFrame(()=>resolve()));
                      const hiddenAfterNine=!findStarEntry();
                      overviewNav?.click();
                      await waitForUi(()=>!!findStarEntry());
                      const starEntry=findStarEntry();
                      starEntry?.click();await new Promise(resolve=>setTimeout(resolve,40));
                      const starEntryBlocked=hiddenInitially && hiddenAfterNine &&
                        !!starEntry && starEntry.disabled && !document.querySelector('.n-modal');
                      const closedStarHandle='00000000-0000-4000-8000-000000000001';
                      const starBoundary=[];
                      for(const [command,args] of [
                        ['stargod_open',{revision:starSettingsBefore.revision}],
                        ['stargod_unlock',{handle:closedStarHandle,password:'native-boundary-fixture'}],
                        ['stargod_query',{handle:closedStarHandle}],
                        ['stargod_receipts',{handle:closedStarHandle}],
                        ['stargod_preview',{handle:closedStarHandle,input:{partner:10,rows:[[38,8],[0,0],[0,0],[0,0]],release:false}}],
                        ['stargod_apply',{handle:closedStarHandle,previewId:'closed-native-preview'}],
                        ['stargod_restore',{handle:closedStarHandle,receiptId:'closed-native-receipt.json'}],
                        ['stargod_close',{handle:closedStarHandle}],
                      ]){
                        try{await invoke(command,args);starBoundary.push({command,rejected:false,boundary:false});}
                        catch(error){const text=String(error);starBoundary.push({command,rejected:true,boundary:command==='stargod_open'
                          ?text.includes('请先建立本机工作区或导入旧版设置')||text.includes('星神穿戴需要当前连接')
                          :text.includes('星神穿戴窗口已关闭')});}
                      }
                      const starSettingsAfter=await invoke('workspace_settings');
                      const starAccountsAfter=await invoke('saved_accounts');
                      const starSessionAfter=await invoke('login_snapshot');
                      check.stargodBoundaryVerified=starEntryBlocked && !starSessionBefore.connected && !starSessionAfter.connected &&
                        starSessionBefore.generation===starSessionAfter.generation && starBoundary.length===8 &&
                        starBoundary.every(row=>row.rejected&&row.boundary) && !document.querySelector('.n-modal') &&
                        JSON.stringify(starSettingsBefore)===JSON.stringify(starSettingsAfter) &&
                        JSON.stringify(starAccountsBefore)===JSON.stringify(starAccountsAfter);
                      check.stargodDiagnostics={passed:check.stargodBoundaryVerified,entryBlocked:starEntryBlocked,
                        ipc:starBoundary,connected:starSessionAfter.connected,
                        settingsUnchanged:JSON.stringify(starSettingsBefore)===JSON.stringify(starSettingsAfter),
                        accountsUnchanged:JSON.stringify(starAccountsBefore)===JSON.stringify(starAccountsAfter)};
                      const desktopSettingsBefore=await invoke('workspace_settings');
                      const desktopAccountsBefore=await invoke('saved_accounts');
                      const desktopSessionBefore=await invoke('login_snapshot');
                      const desktopCareBefore=await invoke('care_snapshot');
                      const preferencesBefore=await invoke('desktop_preferences');
                      const hostBefore=await invoke('desktop_lifecycle_snapshot');
                      const ledger=await invoke('today_diamond_ledger',{query:{settingsRevision:desktopSettingsBefore.revision,accountRevision:desktopAccountsBefore.revision}});
                      [...document.querySelectorAll('nav button')].find(b=>b.title==='执行记录')?.click();
                      await waitForUi(()=>!!document.querySelector('.history-view-switch'));
                      [...document.querySelectorAll('.history-view-switch button')].find(b=>b.textContent.trim()==='钻石账本')?.click();
                      const ledgerMounted=await waitForUi(()=>!!document.querySelector('.diamond-ledger'));
                       const ledgerEmpty=await waitForUi(()=>document.querySelector('.ledger-empty')?.textContent.includes('工作区未就绪'));
                      const ledgerUi=ledgerMounted&&ledgerEmpty&&!document.querySelector('.ledger-error')&&
                        [...document.querySelectorAll('.diamond-ledger button')].some(b=>b.textContent.trim()==='刷新账本'&&!b.disabled);
                      check.diamondLedgerVerified=ledger.sourceAvailable===false&&ledger.available===false&&ledger.initialized===false&&ledger.rows.length===0&&
                        ledger.settingsRevision===desktopSettingsBefore.revision&&ledger.accountRevision===desktopAccountsBefore.revision&&
                        Number.isSafeInteger(ledger.observedAt)&&ledger.day===Math.floor((ledger.observedAt+28800)/86400)&&ledgerUi;
                      [...document.querySelectorAll('nav button')].find(b=>b.title==='设置')?.click();
                      const desktopMounted=await waitForUi(()=>!!document.querySelector('section[aria-label="桌面常驻设置"]'));
                      const closeSwitch=document.querySelector('[role="switch"][aria-label="关闭到托盘"]');
                      const sleepSwitch=document.querySelector('[role="switch"][aria-label="托管时防止休眠"]');
                      let malformedPreferencesRejected=false;
                      try{await invoke('save_desktop_preferences',{revision:preferencesBefore.revision,options:{closeToTray:'invalid',preventSleep:false}});}catch(_){malformedPreferencesRejected=true;}
                      const preferencesAfter=await invoke('desktop_preferences');
                      const hostAfter=await invoke('desktop_lifecycle_snapshot');
                      const desktopSettingsAfter=await invoke('workspace_settings');
                      const desktopAccountsAfter=await invoke('saved_accounts');
                      const desktopSessionAfter=await invoke('login_snapshot');
                      const desktopCareAfter=await invoke('care_snapshot');
                      const desktopUnchanged=JSON.stringify(desktopSettingsBefore)===JSON.stringify(desktopSettingsAfter)&&
                        JSON.stringify(desktopAccountsBefore)===JSON.stringify(desktopAccountsAfter)&&
                        JSON.stringify(desktopSessionBefore)===JSON.stringify(desktopSessionAfter)&&
                        JSON.stringify(preferencesBefore)===JSON.stringify(preferencesAfter)&&
                        desktopCareBefore.owner===null&&desktopCareAfter.owner===null&&
                        desktopCareBefore.runtimeRevision===desktopCareAfter.runtimeRevision&&
                        desktopCareBefore.runtimeEnabled===desktopCareAfter.runtimeEnabled&&
                        desktopCareBefore.pendingId===desktopCareAfter.pendingId;
                      check.desktopLifecycleVerified=hostBefore.supported===true&&hostAfter.supported===true&&hostBefore.phase==='running'&&hostAfter.phase==='running'&&
                        hostBefore.sleepHeld===false&&hostAfter.sleepHeld===false&&
                        typeof hostAfter.trayAvailable==='boolean'&&typeof hostAfter.powerNotifications==='boolean'&&
                        JSON.stringify(hostAfter.options)===JSON.stringify(preferencesAfter.options)&&
                        preferencesAfter.revision===desktopSettingsAfter.revision&&desktopMounted&&!!closeSwitch&&!!sleepSwitch&&
                        closeSwitch.getAttribute('aria-checked')===String(preferencesAfter.options.closeToTray)&&
                        sleepSwitch.getAttribute('aria-checked')===String(preferencesAfter.options.preventSleep)&&malformedPreferencesRejected&&desktopUnchanged;
                      check.diamondLedgerVerified=check.diamondLedgerVerified&&desktopUnchanged;
                      check.desktopDiagnostics={ledger:{passed:check.diamondLedgerVerified,nativePage:ledger,mounted:ledgerMounted,empty:ledgerEmpty},
                        lifecycle:{passed:check.desktopLifecycleVerified,phase:hostAfter.phase,trayAvailable:hostAfter.trayAvailable,powerNotifications:hostAfter.powerNotifications,
                          malformedPreferencesRejected,preferencesUnchanged:JSON.stringify(preferencesBefore)===JSON.stringify(preferencesAfter)},storesAndSessionUnchanged:desktopUnchanged};
                      [...document.querySelectorAll('nav button')].find(b => b.title === '账号管理')?.click();
                      await new Promise(resolve => setTimeout(resolve,200));
                      const batchBefore = await invoke('account_batch_snapshot');
                      let emptyBatchRejected = false, staleBatchStopRejected = false;
                      try { await invoke('start_account_batch',{input:{ids:[],accountRevision:null,settingsRevision:null,mode:'loginOnly',concurrency:12,keys:[]}}); } catch (_) { emptyBatchRejected = true; }
                      try { await invoke('stop_account_batch',{runId:'not-current'}); } catch (_) { staleBatchStopRejected = true; }
                      const batchAfter = await invoke('account_batch_snapshot');
                      const batchUi = document.querySelector('.account-batch');
                      const batchLogin = [...(batchUi?.querySelectorAll('button') || [])].find(b=>b.textContent.trim()==='登录所选账号');
                      check.batchBoundaryVerified = !batchBefore.active && !batchAfter.active && !batchAfter.holdsSessions &&
                        batchAfter.rows.length === 0 && emptyBatchRejected && staleBatchStopRejected &&
                        !!batchUi && batchUi.textContent.includes('仅登录') && batchLogin?.disabled &&
                        batchUi.querySelector('input')?.value === '12';
                       [...document.querySelectorAll('nav button')].find(b=>b.title==='设置')?.click();
                       const setupRemoved = ![...document.querySelectorAll('button')]
                         .some(b=>['创建本机工作区','确认创建'].includes(b.textContent.trim()));
                       const createdLocal = await invoke('create_local_workspace',{revision:desktopSettingsAfter.revision});
                       document.querySelector('[aria-label="重新读取设置"]')?.click();
                       const localVisible = await waitForUi(()=>[...document.querySelectorAll('.setting-row')]
                         .some(row=>row.textContent.includes('资料来源')&&row.textContent.includes('本机工作区')));
                       const local = await invoke('workspace_settings');
                       const localLedger = await invoke('today_diamond_ledger',{query:{
                         settingsRevision:local.revision,accountRevision:desktopAccountsAfter.revision}});
                       const localGift = await invoke('preview_gift_codes',{revision:local.revision});
                       const localVerified = setupRemoved && localVisible && local.taskSource==='local' && local.revision===createdLocal.revision &&
                         local.revision!==desktopSettingsAfter.revision &&
                         JSON.stringify(local.workspace)===JSON.stringify(desktopSettingsAfter.workspace) &&
                         JSON.stringify(local.selected)===JSON.stringify(desktopSettingsAfter.selected) &&
                         JSON.stringify(await invoke('saved_accounts'))===JSON.stringify(desktopAccountsAfter) &&
                         localLedger.sourceAvailable && !localLedger.available && !localLedger.rows.length &&
                         localGift.evidence[0]?.gameplayWrites===0 && !(await invoke('login_snapshot')).connected;
                       check.settingsStoreVerified = check.settingsStoreVerified && localVerified;
                       check.desktopDiagnostics.localWorkspace = {passed:localVerified,setupRemoved,
                         localVisible,nativeSource:local.taskSource,sourceAvailable:localLedger.sourceAvailable};
                    } catch(error) {
                      check.moduleDiagnostics = {...check.moduleDiagnostics,error:String(error)};
                    } finally { await invoke('finish_preview_check',{check}); }
                  })();
                