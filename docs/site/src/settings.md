# Every setting

<!-- Written by crates/argentum-view/tests/settings_page.rs. Do not edit it by hand. -->

`Ctrl ,` opens the settings, and the search there finds each of these by its name. Most
can also be changed by the agent when you ask for it. Every change is listed with **Undo**
in **Settings > General > Recent changes**.

Lists that you fill yourself are described in the guides: [providers](providers.md),
[local models](local-models.md), [permissions](policy-and-approvals.md),
[paired devices](pairing.md) and [widgets](widgets.md).

## General

| Setting | What you can choose | At first |
| --- | --- | --- |
| Language | System, English, Deutsch, Русский | System |

## General > Projects

| Setting | What you can choose | At first |
| --- | --- | --- |
| Worktrees: New chats work in | Project folder, New worktree. In a Git repository | Project folder |

## Appearance

| Setting | What you can choose | At first |
| --- | --- | --- |
| Theme | One of 23 [themes](themes.md) | Argentum |
| Style: Panels | Solid, Frosted, Glass | Frosted |
| Style: Background | Plain, Colors, Desktop | Colors |
| Style: Sidebar and side panel | Joined, Separate | Joined |
| Text and space: Text size | 80% to 140% | 100% |
| Text and space: Density | Compact, Comfortable, Spacious | Comfortable |
| Text and space: Corners | 0% to 200% | 100% |
| Text and space: Chat width | 520 px to 1200 px | 760 px |
| Fonts: Text | A font on your computer | Recommended |
| Fonts: Code | A font on your computer | Recommended |
| Layout: Chat list | By folder, By day | By folder |
| Layout: Side panel | Left, Right | Right |
| Layout: Filled message bubbles | On, Off | On |
| Layout: Reduce motion | On, Off | Off |

## Appearance > What is shown

| Setting | What you can choose | At first |
| --- | --- | --- |
| Chat: Chat list | On, Off | On |
| Chat: Search and commands | On, Off | On |
| Chat: Thinking and steps | On, Off | On |
| Chat: Context ring | On, Off | On |
| Chat: Goal | On, Off | On |
| Side panel: Plan | On, Off | On |
| Side panel: Work | On, Off | On |
| Side panel: Changed files | On, Off | On |
| Side panel: Git changes | On, Off | On |
| Side panel: Files | On, Off | On |
| Side panel: Usage | On, Off | On |
| Side panel: Model requests | On, Off | On |
| Side panel: Session record | On, Off | On |
| Status bar | On, Off | Off |
| Status bar: Context left | On, Off. While Status bar is on | On |
| Status bar: Chat cost | On, Off. While Status bar is on | Off |
| Status bar: Provider limits | On, Off. While Status bar is on | Off |
| Status bar: Cache hits | On, Off. While Status bar is on | Off |

## Models

| Setting | What you can choose | At first |
| --- | --- | --- |
| For each task: Chat | One of your models | None |
| For each task: Thinking | Off, Low, Medium, High, Max | High |
| For each task: Plans | One of your models | Same as chat |
| For each task: Helpers | One of your models. With Helpers from the Marketplace | Same as chat |
| For each task: Helpers at the same time | 1, 2, 3, 4. With Helpers from the Marketplace | 3 |
| For each task: First request | One of your models | Same as chat |
| For each task: Later requests | One of your models | Same as chat |
| For each task: Summaries | One of your models | Same as chat |
| For each task: Chat names | One of your models. While Name chats with a model is on | Same as chat |
| Chats: Name chats with a model | On, Off. One extra request for each chat | Off |
| Chats: Recap after time away | Off, 1 hour, 4 hours, 1 day. One extra request each time | 4 hours |
| Chats: Other models that read images | Names of models. With Images from the Marketplace | None |
| Chats: Summarize older messages at | 20% to 95%. How much of the context is used | 80% |

## Models > Local models

| Setting | What you can choose | At first |
| --- | --- | --- |
| Engine: Graphics memory | Automatic, Processor only, 8 GB, 12 to 16 GB, 24 GB or more. With Local models from the Marketplace | Automatic |
| Fine tuning: Context cache | Automatic, Full, Smaller. With Local models from the Marketplace | Automatic |
| Fine tuning: Flash attention | Automatic, On, Off. With Local models from the Marketplace | Automatic |
| Fine tuning: Temperature | A number. With Local models from the Marketplace | From the model |
| Fine tuning: Top P | A number. With Local models from the Marketplace | From the model |
| Fine tuning: Top K | A number. With Local models from the Marketplace | From the model |
| Fine tuning: Repeat penalty | A number. With Local models from the Marketplace | From the model |

## Agent

| Setting | What you can choose | At first |
| --- | --- | --- |
| Web: Search server | An address. Receives the words that are searched for. With Web search from the Marketplace | None |
| Web: Reach local addresses | On, Off. With Web pages from the Marketplace | Off |

## Agent > Voice

| Setting | What you can choose | At first |
| --- | --- | --- |
| Speaking: Voice | One of the voices of this computer. With Read aloud from the Marketplace | The voice of the system |
| Speaking: Speed | −10 to +10. With Read aloud from the Marketplace | Normal |
| Speaking: Pitch | −10 to +10. With Read aloud from the Marketplace | Normal |
| Speaking: Read every reply | On, Off. With Read aloud from the Marketplace | Off |

## Usage and limits

| Setting | What you can choose | At first |
| --- | --- | --- |
| A run stops at: Tokens | 1,000 to 1,000 million | 10 million |
| A run stops at: Time | 1 min to 7 d | 2 h |
| Costs: Currency | A sign, such as $ | $ |
| Costs: Read provider limits | After a run, 5 min, 15 min, 1 h | 15 min |

## Usage and limits > Tool limits

| Setting | What you can choose | At first |
| --- | --- | --- |
| Lines in one read | 200 to 2,000 | From the model |
| Files in one search | 4,096 to 65,536 | From the model |
| Size of one write | 64 KB to 1 MB | From the model |

## Devices

| Setting | What you can choose | At first |
| --- | --- | --- |
| Let paired devices control Argentum | On, Off | Off |
