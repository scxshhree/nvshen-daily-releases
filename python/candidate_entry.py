"""Isolated candidate entry and frozen task/resource contract verification."""

import hashlib
import importlib
import json
from pathlib import Path, PurePosixPath
import sys


BOOTSTRAP_MODULES = frozenset({
    "struct", "pyimod01_archive", "pyimod02_importers",
    "pyimod03_ctypes", "pyimod04_pywin32",
})


def task_contract(tasks):
    return {key: [task.run.__module__, task.run.__qualname__]
            for key, task in tasks.items()}


def local_safety_contract():
    """Exercise bundled native dependencies with disposable fixture data only."""
    import tempfile
    from credential_store import encode_accounts, decode_accounts
    from spending import BudgetGate, defaults
    rows = [{"account": "fixture", "password": "fixture-only"}]
    encoded = encode_accounts(rows)
    credentials = decode_accounts(encoded) == rows and "password" not in encoded[0]
    with tempfile.TemporaryDirectory() as directory:
        gate = BudgetGate("fixture", "gjx", {"rid": 1, "srv_id": "fixture"},
                          lambda: 1793376000, Path(directory) / "spending.sqlite3", defaults())
        debit = gate.begin("tower", 20, 5000)
        debit.sent()
        debit.confirm(20, 30)
        value = gate.summary()
        budget = value["spent"] == 20 and value["income"] == 30 and value["pending"] == 0
    import base64
    import stargod_access
    envelope = stargod_access._envelope_class()()
    envelope.document.version = 1
    node = envelope.document.nodes.add()
    node.kind = 1
    node.text.value = 'password ="fixture-only"'
    payload = {"clientVars": {"collab_client_vars": {"initialAttributedText": {
        "text": [base64.b64encode(envelope.SerializeToString()).decode()]}}}}
    text, title = stargod_access.document_text(payload)
    cloud = stargod_access.parse_password(text, title) == "fixture-only"
    return {"currentUserCredentialRoundtrip": credentials, "grossBudgetSqlite": budget,
            "cloudPasswordProtobufFixture": cloud,
            "fixtureOnly": True}


def config_contract():
    import battle_info
    import formation_data
    import formation_runtime
    import probe_grow
    import task_feature
    import training_runtime
    import practise_runtime
    import dispatch_runtime
    import festival_runtime
    import daily_rewards_runtime
    import planes_runtime
    import element_runtime
    import battlepass_runtime
    import stargod_runtime
    import stargod_equipment
    import holy_refine
    import public_profile
    import summon_runtime
    import yanfu_runtime
    import halidom_runtime
    import usegift_runtime
    import stonedun_runtime
    import heaven_runtime
    import date_runtime
    import guildsecret_runtime
    import labyrinth_runtime
    import bossrealm_runtime
    import mall_buy
    from task_registry import TASK_KEY_ALIASES
    from paths import res_path
    with open(res_path("protos.json"), encoding="utf-8") as stream:
        asset_fields = json.load(stream)["recv"]["10302"]
    equipment = task_feature.eqm_compose_table()
    practise = practise_runtime.load_rules()
    dispatch = dispatch_runtime.load_rules()
    growth = probe_grow.cfg()
    shop_catalog = mall_buy.load_catalog()
    if not growth.base or not growth.lev or not growth.brach or not growth.star:
        raise RuntimeError("Partner growth configuration is missing")
    if not equipment.get("groups") or not equipment.get("by_id"):
        raise RuntimeError("Equipment configuration is missing")
    import cross_arena
    values = {"crossArenaRules": cross_arena.load_rules(),
              "formations": formation_data.load(),
              "hallowsNames": formation_runtime.hallows_names(),
              "growthBase": growth.base,
              "growthLevels": growth.lev,
              "growthBreaks": {str(key): value for key, value in growth.brach.items()},
              "growthStars": {str(key): value for key, value in growth.star.items()},
              "growthAwaken": {str(key): value for key, value in growth.awake.items()},
              "battleTypes": battle_info.types(force=True),
              "combatSpeeds": battle_info.combat_speed(),
              "equipmentRecipes": equipment["by_id"],
              "equipmentGroups": [
                  {"ids": group["ids"], "type": group["type"]}
                  for group in equipment["groups"]],
              "trainingLevels": training_runtime.load_config(),
              "practiseFloors": practise["floors"],
              "practisePurchaseCost": practise["buyCost"],
              "dispatchOrders": dispatch["orders"],
              "dispatchConditions": dispatch["conditions"],
              "dispatchPartners": dispatch["partners"],
              "dispatchRefresh": dispatch["refresh"],
              "assetFields": asset_fields,
              "festivalQuests": festival_runtime.load_config(),
              "journalSecretPeriods": daily_rewards_runtime.seven_goal_config(),
              "planesEvents": planes_runtime.load_rules()["events"],
              "planesBuffs": planes_runtime.load_rules()["buffs"],
              "planesOrders": planes_runtime.load_rules()["orders"],
              "elementTemples": element_runtime.load_rules()["temples"],
              "elementGroups": element_runtime.load_rules()["groups"],
              "battlepassRewards": battlepass_runtime.load_rules(),
              "petEventTypes": daily_rewards_runtime.homepet_rules(),
              "eliteRankRewards": daily_rewards_runtime.elite_rank_rules(),
              "newOrderRewards": daily_rewards_runtime.new_order_rules(),
              "hallowsTaskRewards": daily_rewards_runtime.hallows_task_rules(),
              "luckyProgressRewards": daily_rewards_runtime.lucky_reward_rules(),
              "stargodUpgradeLevels": stargod_runtime.load_rules()["levels"],
              "stargodEquipment": stargod_equipment.rules()["fish"],
              "holyRefine": holy_refine.rules()["items"],
              "publicProfileRules": public_profile.rules(),
              "itemLotteryRules": {kind: summon_runtime.load_rules(kind)
                                   for kind in summon_runtime.NAMES},
              "yanfuTreasures": yanfu_runtime.load_rules()["items"],
              "halidomBadges": halidom_runtime.load_rules(),
              "selectableTokenGifts": usegift_runtime.load_rules(),
              "dailyResourceTypes": stonedun_runtime.load_rules()["types"],
              "ruinsChapters": heaven_runtime.load_rules()["chapters"],
              "ruinsPrayerGroups": heaven_runtime.load_rules()["groups"],
              "dateRules": date_runtime.load_rules(),
              "guildSecretBosses": guildsecret_runtime.load_rules()["bosses"],
              "labyrinthRules": labyrinth_runtime.load_rules(),
              "bossSecretRealms": bossrealm_runtime.load_rules()["realms"],
              "holidayBossCamps": __import__("world_boss").load_rules()["camps"],
              "normalShopCart": {str(eid): dict(shop_catalog[eid],
                                              requestedPeriod=period, requestedLimit=count)
                                for eid, period, count in mall_buy.TARGETS},
              "storySweepRules": __import__("story_sweep_runtime").load_rules(),
              "taskKeyAliases": TASK_KEY_ALIASES}
    hashes = {}
    for key, value in values.items():
        normalized = json.loads(json.dumps(value))
        encoded = json.dumps(normalized, sort_keys=True, separators=(",", ":")).encode()
        hashes[key] = hashlib.sha256(encoded).hexdigest()
    return dict({key: len(value) for key, value in values.items()}, hashes=hashes)


def validate_manifest(manifest, tasks, version, build, resolve):
    failures = []
    if manifest.get("schema") != 1 or manifest.get("version") != version or manifest.get("build") != build:
        failures.append("Candidate version/build contract mismatch")
    expected = manifest.get("tasks")
    actual = task_contract(tasks)
    if not isinstance(expected, dict) or not expected or expected != actual:
        failures.append("Registered task keys or implementations differ from build input")
    assets = manifest.get("assets")
    if not isinstance(assets, dict) or not assets:
        failures.append("No pinned resource inventory")
        assets = {}
    for name, expected_hash in assets.items():
        relative = PurePosixPath(name)
        if relative.is_absolute() or ".." in relative.parts or "\\" in name or ":" in name:
            failures.append("Invalid resource path")
            continue
        try:
            with open(resolve(name), "rb") as stream:
                digest = hashlib.sha256(stream.read()).hexdigest()
            if digest != expected_hash:
                failures.append("Resource checksum mismatch: " + name)
        except OSError:
            failures.append("Resource missing: " + name)
    return {"passed": not failures, "failures": failures, "tasks": len(actual),
            "resources": len(assets), "fullFunctionVerified": False}


def external_module_origins(modules, root):
    root = Path(root).resolve()
    external = {}
    for name, module in list(modules.items()):
        file = getattr(module, "__file__", None)
        if not file:
            continue
        # CArchive startup PYMODULE entries use these synthetic relative names.
        if name in BOOTSTRAP_MODULES and file == name + ".py":
            continue
        path = Path(file).resolve()
        if root != path and root not in path.parents:
            external[name] = str(path)
    return external


def main():
    if "--candidate-security-selfcheck" in sys.argv:
        from candidate_security_check import run
        return run()
    if "--apply-app-update" in sys.argv:
        from app_updater import helper_main
        index = sys.argv.index("--apply-app-update")
        return helper_main(sys.argv[index + 1])
    if "--candidate-battle-fixture" in sys.argv:
        from candidate_battle_fixture import run_from_file
        index = sys.argv.index("--candidate-battle-fixture")
        return run_from_file(sys.argv[index + 1] if index + 1 < len(sys.argv) else "")
    if "--candidate-live-readonly" in sys.argv:
        from candidate_live import run_from_file
        index = sys.argv.index("--candidate-live-readonly")
        return run_from_file(sys.argv[index + 1] if index + 1 < len(sys.argv) else "")
    if "--candidate-selfcheck" not in sys.argv:
        from nvshen_gui import main as gui_main
        return gui_main()
    from paths import app_path, res_path, lua_config_path
    import app_info
    import os
    import task_runner

    try:
        with open(res_path("candidate_manifest.json"), encoding="utf-8") as stream:
            manifest = json.load(stream)
        result = validate_manifest(manifest, task_runner.build_tasks(),
                                   app_info.VERSION, app_info.BUILD, res_path)
        result["sharedRuntimeOrigins"] = {
            name: importlib.import_module(name).__file__
            for name in ("daily_rewards_runtime", "arena_runtime", "equipment_runtime",
                         "donation_runtime", "homeworld_runtime", "training_runtime",
                         "primus_runtime", "practise_runtime", "guildwar_runtime",
                         "limitexercise_runtime", "guildbox_runtime", "dispatch_runtime",
                         "festival_runtime", "formation_runtime", "content_runtime",
                         "planes_runtime", "element_runtime", "guildboss_runtime", "unattended_runtime",
                         "care_settings", "gem_care", "credential_store", "spending",
                         "desktop_runtime", "maintenance_tools", "maintenance_ui",
                         "replay_runtime", "battlepass_runtime", "stargod_runtime",
                         "stargod_equipment", "stargod_equipment_ui", "stargod_access", "stargod_access_ui",
                         "holy_refine", "holy_refine_ui", "holy_refine_policy",
                         "public_profile", "public_profile_ui", "summon_runtime", "yanfu_runtime",
                         "connection_recovery",
                         "halidom_runtime", "usegift_runtime", "stonedun_runtime", "heaven_runtime",
                         "activity_categories_runtime", "reset_runtime", "pvp_runtime", "date_runtime",
                         "blackshop_runtime", "exchange_runtime", "guildsecret_runtime", "bossrealm_runtime",
                         "gift_code", "story_sweep_runtime")}
        result["loginInfrastructureOrigins"] = {
            name: importlib.import_module(name).__file__
            for name in ("offline_login3", "parse_proto_mate")}
        result["configContract"] = config_contract()
        result["localSafetyVerification"] = local_safety_contract()
        if not all(result["localSafetyVerification"].values()):
            result["failures"].append("Bundled credential or spending dependency failed")
        if result["configContract"] != manifest.get("configContract"):
            result["failures"].append("Parsed gameplay configuration differs from build input")
        if not getattr(sys, "frozen", False):
            result["failures"].append("Candidate validation requires a frozen executable")
        else:
            result["externalModuleOrigins"] = external_module_origins(sys.modules, sys._MEIPASS)
            result["syntheticBootstrapModules"] = sorted(
                name for name in BOOTSTRAP_MODULES
                if getattr(sys.modules.get(name), "__file__", None) == name + ".py")
            if result["externalModuleOrigins"]:
                result["failures"].append("Modules were imported from outside the executable")
            import battle_info
            import formation_data
            import task_feature
            import training_runtime
            import practise_runtime
            import dispatch_runtime
            import festival_runtime
            locations = {"formation_data.lua": formation_data.LUA,
                         "hallows_data.lua": lua_config_path("hallows_data.lua"),
                         "partner_data.lua": lua_config_path("partner_data.lua"),
                         "partner_awaken_data.lua": lua_config_path("partner_awaken_data.lua"),
                         "arena_cluster_data.lua": lua_config_path("arena_cluster_data.lua"),
                         "combat_type_data.lua": str(Path(battle_info.CFG_DIR)
                                                   / "combat_type_data.lua"),
                         "partner_eqm_data.lua": task_feature.eqm_compose_table()["path"],
                         "training_camp_cfg.json": str(training_runtime.config_path()),
                         "practise_tower_cfg.json": str(practise_runtime.config_path()),
                         "dispatch_cfg.json": str(dispatch_runtime.config_path()),
                         "festival_quest_cfg.json": str(festival_runtime.config_path()),
                         "seven_goal_cfg.json": res_path("seven_goal_cfg.json"),
                         "planes_cfg.json": res_path("planes_cfg.json"),
                         "element_cfg.json": res_path("element_cfg.json"),
                         "battlepass_cfg.json": res_path("battlepass_cfg.json"),
                         "homepet_cfg.json": res_path("homepet_cfg.json"),
                         "hallows_task_cfg.json": res_path("hallows_task_cfg.json"),
                         "lucky_reward_cfg.json": res_path("lucky_reward_cfg.json"),
                         "stargod_cfg.json": res_path("stargod_cfg.json"),
                         "stargod_equipment_cfg.json": res_path("stargod_equipment_cfg.json"),
                         "holy_refine_cfg.json": res_path("holy_refine_cfg.json"),
                         "yanfu_cfg.json": res_path("yanfu_cfg.json"),
                         "halidom_cfg.json": res_path("halidom_cfg.json"),
                         "usegift_cfg.json": res_path("usegift_cfg.json"),
                         "stonedun_cfg.json": res_path("stonedun_cfg.json"),
                         "heaven_cfg.json": res_path("heaven_cfg.json"),
                         "date_cfg.json": res_path("date_cfg.json"),
                         "guildsecret_cfg.json": res_path("guildsecret_cfg.json"),
                         "bossrealm_cfg.json": res_path("bossrealm_cfg.json")}
            root = Path(sys._MEIPASS).resolve()
            result["externalConfigPaths"] = {
                name: path for name, path in locations.items()
                if root not in Path(path).resolve().parents}
            if result["externalConfigPaths"]:
                result["failures"].append("Gameplay configs were resolved outside the executable")
        result["passed"] = not result["failures"]
    except Exception as error:
        result = {"passed": False, "error": type(error).__name__,
                  "fullFunctionVerified": False}
    os.makedirs(app_path("logs"), exist_ok=True)
    with open(app_path("logs/candidate_selfcheck.json"), "w", encoding="utf-8") as stream:
        json.dump(result, stream, ensure_ascii=False, indent=2)
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
