"""Build-time source sanitization; private stores never enter frozen releases."""

import ast
import io
import json
from pathlib import Path
import re
import tokenize


def private_values():
    import account_dialog
    import sanitize
    values = set(sanitize.CHARACTER_NAMES)
    for row in account_dialog.load_accounts():
        for key in ("account", "password"):
            if isinstance(row.get(key), str) and len(row[key]) >= 3:
                values.add(row[key])
    return sorted(values, key=len, reverse=True)


def scrub_string(text, values):
    for value in values:
        if text == value:
            return ""
        if value.isascii() and value.isalnum():
            text = re.sub(r"(?<![A-Za-z0-9_])" + re.escape(value) + r"(?![A-Za-z0-9_])",
                          "[redacted]", text)
        else:
            text = text.replace(value, "[redacted]")
    return text


def scrub_data(folder, values=None):
    values = private_values() if values is None else values
    def clean(value):
        if isinstance(value, str):
            return scrub_string(value, values)
        if isinstance(value, list):
            return [clean(item) for item in value]
        if isinstance(value, dict):
            return {key: clean(item) for key, item in value.items()}
        return value
    for path in Path(folder).rglob("*"):
        if path.is_file() and path.suffix in (".json", ".txt", ".md"):
            original = path.read_text(encoding="utf-8-sig")
            if path.suffix == ".json":
                value = json.loads(original)
                updated = clean(value)
                if value != updated:
                    path.write_text(json.dumps(updated, ensure_ascii=False, indent=2), encoding="utf-8")
            else:
                updated = scrub_string(original, values)
                if updated != original:
                    path.write_text(updated, encoding="utf-8")


class PublicSource(ast.NodeTransformer):
    def __init__(self, values):
        self.values = values

    def visit_Constant(self, node):
        if isinstance(node.value, str):
            node.value = scrub_string(node.value, self.values)
        return node

    def visit_Module(self, node):
        return self.without_docstring(node)

    visit_FunctionDef = visit_Module
    visit_AsyncFunctionDef = visit_Module
    visit_ClassDef = visit_Module

    def without_docstring(self, node):
        if (node.body and isinstance(node.body[0], ast.Expr)
                and isinstance(node.body[0].value, ast.Constant)
                and isinstance(node.body[0].value.value, str)):
            node.body.pop(0)
        if not node.body:
            node.body.append(ast.Pass())
        return self.generic_visit(node)


def prepare_sources(source, destination, values=None, modules=None):
    source, destination = Path(source), Path(destination)
    destination.mkdir(parents=True, exist_ok=False)
    values = private_values() if values is None else values
    paths = list(source.glob("*.py")) if modules is None else [source / (name + ".py") for name in modules]
    seen, count = set(), 0
    while paths:
        path = paths.pop()
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        if path.name.startswith("test") or path.name in ("seed_accounts.py", "release_privacy.py"):
            continue
        original = path.read_text(encoding="utf-8-sig")
        tree = ast.parse(original)
        if modules is not None:
            for node in ast.walk(tree):
                imports = ([entry.name for entry in node.names] if isinstance(node, ast.Import)
                           else [node.module] if isinstance(node, ast.ImportFrom) and node.module else [])
                paths.extend(source / (name.split(".")[0] + ".py") for name in imports)
        docs = set()
        for node in ast.walk(tree):
            if (isinstance(node, (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))
                    and node.body and isinstance(node.body[0], ast.Expr)
                    and isinstance(node.body[0].value, ast.Constant)
                    and isinstance(node.body[0].value.value, str)):
                doc = node.body[0].value
                docs.add((doc.lineno, doc.col_offset))
        tokens = []
        for token in tokenize.generate_tokens(io.StringIO(original).readline):
            if token.type == tokenize.COMMENT:
                token = token._replace(string="")
            elif token.type == tokenize.STRING:
                if token.start in docs:
                    token = token._replace(string="''")
                else:
                    try:
                        value = ast.literal_eval(token.string)
                    except (ValueError, SyntaxError):
                        token = token._replace(string=scrub_string(token.string, values))
                    else:
                        if isinstance(value, str):
                            cleaned = scrub_string(value, values)
                            if cleaned != value:
                                token = token._replace(string=repr(cleaned))
            tokens.append(token)
        text = tokenize.untokenize(tokens)
        compile(text, path.name, "exec")
        (destination / path.name).write_text(text, encoding="utf-8")
        count += 1
    return count
