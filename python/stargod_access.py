"""Fresh cloud password verification for the equipment window, without disk cache."""

import base64
import hashlib
import hmac
import json
import re
import time
import urllib.request

DOC_ID = "unconfigured"
DOC_URL = "https://docs.qq.com/doc/" + DOC_ID
TIMEOUT = 8
MAX_RESPONSE = 1024 * 1024


def _envelope_class():
    from google.protobuf import descriptor_pb2, descriptor_pool, message_factory
    schema = descriptor_pb2.FileDescriptorProto(name="stargod_cloud_document.proto",
                                                package="stargod_cloud", syntax="proto2")
    for name in ("Envelope", "Document", "Node", "Text"):
        schema.message_type.add(name=name)

    def field(index, name, number, kind, target=None, repeated=False):
        item = schema.message_type[index].field.add(
            name=name, number=number, type=kind, label=3 if repeated else 1)
        if target:
            item.type_name = ".stargod_cloud." + target

    field(0, "document", 1, 11, "Document")
    field(1, "version", 1, 13)
    field(1, "nodes", 2, 11, "Node", repeated=True)
    field(2, "kind", 1, 13)
    field(2, "text", 6, 11, "Text")
    field(3, "value", 1, 9)
    pool = descriptor_pool.DescriptorPool()
    pool.Add(schema)
    descriptor = pool.FindMessageTypeByName("stargod_cloud.Envelope")
    factory = getattr(message_factory, "GetMessageClass", None)
    return factory(descriptor) if factory else message_factory.MessageFactory(pool).GetPrototype(descriptor)


def document_text(payload):
    if not isinstance(payload, dict):
        raise ValueError("云端文档格式无效")
    variables = payload.get("clientVars") or {}
    title = variables.get("title") or (payload.get("bodyData") or {}).get("initialTitle") or ""
    attributed = (variables.get("collab_client_vars") or {}).get("initialAttributedText") or {}
    chunks = attributed.get("text")
    if not isinstance(chunks, list) or not 1 <= len(chunks) <= 16:
        raise ValueError("云端文档正文不可读，请检查分享权限")
    envelope = _envelope_class()
    texts = []
    for chunk in chunks:
        if not isinstance(chunk, str) or len(chunk) > MAX_RESPONSE:
            raise ValueError("云端文档正文格式无效")
        raw = base64.b64decode(chunk, validate=True)
        message = envelope()
        message.ParseFromString(raw)
        if message.document.version != 1:
            raise ValueError("云端文档版本不受支持")
        for node in message.document.nodes:
            if node.kind == 1 and node.HasField("text"):
                texts.append(node.text.value)
    if not texts or sum(map(len, texts)) > 65536:
        raise ValueError("云端文档未找到密码正文")
    return "\n".join(texts), title


def parse_password(text, title=""):
    lines = []
    for line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = line.strip().lstrip("\ufeff")
        if not line or not any(character.isprintable() for character in line):
            continue
        if line == title or line == "星神穿戴密码":
            continue
        if any(ord(character) < 32 for character in line):
            raise ValueError("云端密码正文含无效字符")
        lines.append(line)
    body = "\n".join(lines)
    if body.startswith("{"):
        try:
            value = json.loads(body)
        except Exception:
            raise ValueError("云端密码配置不是有效JSON") from None
        if not isinstance(value, dict) or value.get("enabled", True) is not True:
            raise ValueError("星神穿戴已被云端关闭")
        password = value.get("password")
    elif len(lines) == 1:
        match = re.fullmatch(r"(?:password|密码|星神穿戴密码)\s*[:=：]\s*(.+)", lines[0], re.I)
        value = match.group(1).strip() if match else lines[0]
        if value.startswith('"'):
            try:
                password = json.loads(value)
            except Exception:
                raise ValueError("云端密码引号格式无效") from None
        else:
            password = value
    else:
        raise ValueError("云端文档应只保留一项password配置")
    if (not isinstance(password, str) or not 1 <= len(password) <= 256
            or any(not character.isprintable() for character in password)):
        raise ValueError("云端未设置有效密码")
    return password


def fetch_password():
    url = ("https://docs.qq.com/dop-api/opendoc?u=&id=" + DOC_ID
           + "&normal=1&outformat=1&noEscape=1&commandsFormat=1"
           + "&doc_chunk_version=3&preview_token=&doc_chunk_flag=1"
           + "&callback=cb&xsrf=&_t=" + str(time.time_ns()))
    request = urllib.request.Request(url, headers={
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
        "Referer": DOC_URL, "Accept": "application/json,*/*",
        "Cache-Control": "no-cache"})
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
            raw = response.read(MAX_RESPONSE + 1)
        if len(raw) > MAX_RESPONSE:
            raise ValueError("云端文档内容过大")
        text = raw.decode("utf-8")
        match = re.fullmatch(r"\s*\w+\((.*)\)\s*;?\s*", text, re.S)
        payload = json.loads(match.group(1) if match else text)
        body, title = document_text(payload)
        return parse_password(body, title)
    except ValueError as error:
        # Parsing errors from dependencies may contain the secret document text.
        if str(error).startswith(("云端", "星神穿戴")):
            raise
        raise ValueError("云端密码格式无法读取，请检查文档") from None
    except Exception:
        raise RuntimeError("云端密码读取失败，请检查网络与文档分享权限") from None


def verify_password(attempt):
    if not isinstance(attempt, str) or not 1 <= len(attempt) <= 256:
        raise ValueError("请输入星神穿戴密码")
    expected = fetch_password()
    return hmac.compare_digest(hashlib.sha256(attempt.encode("utf-8")).digest(),
                               hashlib.sha256(expected.encode("utf-8")).digest())
