# Writes the bodies, one "<type>\t<body>" a line. Fixed seed: the same every run.
import json, random

random.seed(2987)
ABSENT = object()
TEXT = [ABSENT, None, "", " ", "  ", "\t\n", "\u00a0", "\u200b", "a", "ab", "abc", "abcd", "abcde",
        "abcdef", "abcdefg", "abcdefghi", "é", "éé", "\U0001F600", "\U0001F600\U0001F600",
        "\U0001F600\U0001F600\U0001F600", "a@b", "@", "a@", "@b", "a@b@c", " a@b ", "é@é.é",
        "abc-9", "abc\n", "abc\n\n", "\nabc", "1234", "1234\n", "12345", "１２３４",
        "A_.@", "AB", "Ab cd", "  x  ", "   x", "\u3000ab\u3000"]
WRONG = [1, 0, True, [], {}, 1.5]
NUMBER = [ABSENT, 0, 1, 17, 18, -1, "x", None, 1.5, 3000000000]
# A number written as text and the depth limit of 32 are the work of the
# runtime's body check (rows 2890, 2909), which this judge does not call.
FLAG = [ABSENT, True, False, None, "true", 1]
ITEM = [ABSENT, None, {}, {"title": "", "count": 0}, {"title": "t", "count": 1}, "x", []]


def text():
    return random.choice(WRONG) if random.random() < 0.04 else random.choice(TEXT)


def obj(**fields):
    return {k: v for k, v in ((k, f()) for k, f in fields.items()) if v is not ABSENT}


def texts():
    r = random.random()
    if r < 0.3:
        return random.choice([ABSENT, None, [], "a", 1])
    return [random.choice([t for t in TEXT if t is not ABSENT]) for _ in range(random.randint(1, 4))]


pick = lambda values: lambda: random.choice(values)
account = lambda: random.choice([ABSENT, None, "x"]) if random.random() < 0.08 else obj(
    userName=text, email=text, password=text, age=pick(NUMBER))
article = lambda: random.choice([ABSENT, None, 1]) if random.random() < 0.08 else obj(
    body=text, tagList=texts, title=text, bio=text,
    tagListSet=pick([ABSENT] * 9 + [True]), extra=pick([ABSENT] * 9 + [1]))
TYPES = {
    "Register": lambda: obj(user=account),
    "Names": lambda: obj(id=text, urlValue=text, userName=text, some_Name=text, line2Text=text),
    "Suffix": lambda: obj(a=text, b=text, on=pick(FLAG)),
    "Pattern": lambda: obj(slug=text, code=text, pin=text),
    "Basket": lambda: obj(tags=texts, codes=texts, first=pick(ITEM)),
    "Stops": lambda: obj(a=text, b=text, item=pick(ITEM)),
    "Deep": lambda: obj(user=account),
    "Change": lambda: obj(article=article),
}
BROKEN = ["", "null", "{", "{}x", "[]", "1", '"a"', "{'a':1}", '{"a":1,}', "{/**/}",
          "[" * 200 + "]" * 200, '{"x":' * 20 + "1" + "}" * 20]
for name, make in TYPES.items():
    for body in BROKEN:
        print(f"{name}\t{body}")
    for _ in range(700):
        print(f"{name}\t{json.dumps(make(), ensure_ascii=random.random() < 0.5)}")

# The binder with setter bodies: each property missing, null, empty, given
# twice (also with a wrong value first), in another case, and of another kind.
VALUES = {"body": ['"b"', '" x "'], "tagList": ['["a"]', '[" a ", ""]'],
          "title": ['"t"', '"  long  "'], "bio": ['"o"', '" "']}
EMPTY = ['null', '""', '[]', '{}', '1', 'true', '[null]', '[1]']
parts = []
for name, values in VALUES.items():
    other = [name.upper(), name.capitalize()]
    one = [f'"{name}":{v}' for v in values + EMPTY]
    parts.append(one)
    one += [f'"{k}":{v}' for k in other for v in values + ["null"]]
    one += [f'"{a}":{x},"{b}":{y}' for a in [name, other[0]] for b in [name, other[0]]
            for x in values + ["null", "1"] for y in values + ["null", "1"]]
bodies = ["", "null", "{}", "[]", '{"article":null}', '{"article":{}}', '{"article":1}',
          '{"article":[]}', '{"article":""}', '{"Article":{"title":"t"}}',
          '{"article":{"title":"t"},"article":{"bio":"o"}}',
          '{"article":{"title":1},"article":{"title":"t"}}',
          '{"article":{"title":"t"},"ARTICLE":{}}',
          '{"article":{"tagListSet":true,"titleSet":true,"TagListSet":true}}',
          '{"article":{"_title":"t","_tagList":[]}}']
for one in parts:
    bodies += ['{"article":{%s}}' % p for p in one]
for _ in range(1500):
    some = [random.choice(one) for one in parts if random.random() < 0.5]
    random.shuffle(some)
    bodies.append('{"article":{%s}}' % ",".join(some))
for body in bodies:
    print(f"Bind\t{body}")
