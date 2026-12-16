from dataclasses import dataclass


@dataclass
class Note:
    title: str
    body: str
    tags: str = ""  # comma-separated

    def tag_list(self):
        return [t for t in self.tags.split(",") if t]
