# The iPhone app's App Store page

What `tools/app-store.py prepare` puts on the App Store page, by locale:

| File | Field | Limit |
| --- | --- | --- |
| `promotional-text.txt` | Promotional text | 170 characters |
| `description.txt` | Description | 4,000 characters |
| `keywords.txt` | Keywords, separated by commas | 100 characters |
| `whats-new.txt` | What's new in this version | 4,000 characters |
| `screenshots/*.png` | Screenshots, in the order of their names | 1320 x 2868 (6.9-inch), up to 10 |

The App Store scales the 6.9-inch screenshots down for smaller phones.
They are taken by the iOS workflow (`gh workflow run ios.yml -f
screenshots=true -f store=true -f testflight=false`) from the app's tour.

The App Store workflow prepares a version and sends it for review:

```bash
gh workflow run app-store.yml -f action=status
gh workflow run app-store.yml -f action=prepare -f version=2.0.0 -f build=280
gh workflow run app-store.yml -f action=submit -f version=2.0.0
```
