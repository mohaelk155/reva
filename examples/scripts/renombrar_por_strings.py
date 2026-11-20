# Renombra funciones sin nombre según la primera string que usan (típico en binarios stripped).
import re
import reva

renamed = 0
for f in reva.functions():
    if not f.name.startswith("sub_"):
        continue
    for i in f.disasm():
        if i.comment and i.comment.startswith(('"', '@"')):
            word = re.sub(r"[^A-Za-z0-9]+", "_", i.comment.strip('@"'))[:32].strip("_")
            if word:
                new = f"str_{word}_{f.start & 0xffff:04x}"
                reva.set_name(f.start, new)
                reva.set_comment(f.start, f"renombrada por script: usa {i.comment}")
                print(f"{f.start:#x}: {f.name} -> {new}")
                renamed += 1
                break
print("renombradas:", renamed)
