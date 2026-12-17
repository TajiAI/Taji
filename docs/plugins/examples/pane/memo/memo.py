import taji

p = taji.plugin()


@p.verb("memo/write")
def write(args, bindings):
    p.set("memo", {"text": args["text"]})
    return {"wrote": args["text"]}


p.run()
