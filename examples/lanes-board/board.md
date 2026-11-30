---
markban: 0.1
title: Website relaunch
rules:
  - A card whose work is split into other cards is done.
columns:
  - id: todo
    name: To do
  - id: doing
    name: Doing
  - id: done
    name: Done
lanes:
  - id: design
    name: Design
    rules:
      - A design card goes to Done once the design is in the file.
  - id: dev
    name: Development
    color: teal
---

A board with two swimlanes. Cards without a lane are shown in a last row, "No lane".
