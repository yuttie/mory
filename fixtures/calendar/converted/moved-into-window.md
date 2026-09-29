---
tags:
    - ical
events:
    Inventory:
        start: 2024-01-09 08:00:00+09:00
        end: 2024-01-09 10:00:00+09:00
        repeat:
            byday:
                - 2tue
            freq: monthly
            tz: Asia/Tokyo
            wkst: mon
        overrides:
            - at: 2024-05-14 08:00:00+09:00
              end: 2024-05-30 09:00:00+09:00
              name: Inventory, moved
              start: 2024-05-30 08:00:00+09:00
        ical:
            calendar: fixture
            uid: moved-into-window@example
---

# Inventory
