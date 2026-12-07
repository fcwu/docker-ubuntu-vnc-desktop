## ADDED Requirements

### Requirement: UTF-8 locale
The desktop session and the programs it starts SHALL run with `LANG=C.UTF-8` unless the container is started with its own `LANG`, in which case that value SHALL be used.

#### Scenario: Default locale
- **WHEN** a container starts without `LANG`
- **THEN** `locale` in the desktop terminal reports `LANG=C.UTF-8`

#### Scenario: GNOME Terminal opens
- **WHEN** the Terminal icon in the dock of a `gnome` container is clicked
- **THEN** a GNOME Terminal window opens

#### Scenario: Own locale
- **WHEN** a container starts with `-e LANG=zh_TW.UTF-8` on an image that has that locale
- **THEN** the desktop session runs with `LANG=zh_TW.UTF-8`
