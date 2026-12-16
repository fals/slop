def by_tag(notes, tag):
    return [n for n in notes if tag in n.tags.split(",")]


def by_text(notes, text):
    text = text.lower()
    return [n for n in notes if text in n.title.lower() or text in n.body.lower()]
