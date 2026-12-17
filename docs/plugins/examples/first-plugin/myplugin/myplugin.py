import taji

p = taji.plugin()


@p.verb("myplugin/say")
def say(args, bindings):
    text = args.get("text")
    if not isinstance(text, str):
        raise taji.Refused(400, "bad_args", "`text` is a string")
    p.set("myplugin", {"text": text})
    return {"said": text}


p.run()
