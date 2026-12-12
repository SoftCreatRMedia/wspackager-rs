# Application icon

The transparent master is `wspackager.png`. The built-in image generator used this prompt.

> Create one original Windows desktop application icon for WoltLab Suite Packager. A single bold isometric sealed parcel, with rich petrol-blue and teal faces, a bright mint top face and a broad contrasting ivory packing tape stripe folding over the top, a crisp zigzag notch in the tape edge. Premium modern Fluent-style softly rounded geometry, subtle polished shading, a clean silhouette readable at 16 px. Standalone object centered, square canvas, nearly edge to edge, 5% padding. Transparent background. No text, letters, badges, surrounding tile, backdrop or cast shadow.

The 256 px PNG is shared by Windows notifications, the AppImage and the Debian package.
The Windows executable and MSI use the same multi-resolution ICO file. To regenerate
it with ImageMagick, run this command from the repository root.

```sh
convert assets/wspackager.png -define icon:auto-resize=256,128,96,64,48,40,32,24,20,16 assets/wspackager.ico
```

The Windows wizard, MSI and macOS package use `setup.png`. The built-in image
generator used the 256 px icon as a reference for a mint and navy parcel
above a lit glass platform, with circuit traces on a dark teal background.
The installer build scripts resize this portrait for each platform.

The Windows setup wizard embeds the unmodified Regular and SemiBold TTFs from
[Geist 1.10.0](https://github.com/vercel/geist-font/releases/tag/v1.10.0).
They load only in the setup process. The [SIL Open Font License](geist/OFL.txt)
also appears in the wizard's Licenses view.
