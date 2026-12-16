def markdown(notes):
    out = []
    for n in notes:
        out.append(f"## {n.title}")
        if n.tags:
            out.append("tags: " + ", ".join(n.tag_list()))
        out.append("")
        out.append(n.body)
        out.append("")
    return "\n".join(out)
