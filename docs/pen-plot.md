# Pen plotter

Experimental desktop support for the UUNA TEK iDraw H A2 and related sizes.
The fork uses the vendor's separately installed [idrawcli](https://uunatek.com/pages/uuna-tek-idraw-cli-reference).
It does not send laser G-code. No extension, firmware or driver is bundled.

## Plot now on Windows

Open a drawing and use **Machine > Plot now…** or **Ctrl+Alt+P**.
On first use in a session, select your installed PlotNu.exe companion.
It is a separate local application and is not included in this repository or the Windows test build.
Use **Plot nu** there to draw the preview once. The editor shortcut only opens a preview.
Closing the preview releases the temporary page. Open a new preview after an edit.

This command exports the current visible paths in millimetres, including unsaved edits.
The page must fit A2 in either orientation. No save dialog, serial settings or copying
between applications is needed. The editor calls the selected program directly with
`--snapshot` and an absolute path to the temporary SVG. The helper must stay open
until the user closes the preview. Neither a device command nor a scheduled job is
part of the file. The editor waits for the helper to exit before allowing another job.

The separate **Pen plotter…** dialog below uses the standard iDraw CLI. Its manual
settings are for a compatible DrawCore controller. For EBB firmware, use the companion
with the matching H SE driver. Never choose a controller solely by paper size.

## Standard CLI on Windows

1. Unzip the test build into a new writable folder and keep `portable.txt` next to
   `StencilCraft-Pen-Test.exe`. Launch it there. Open **Machine > Pen plotter…**.
   A system-wide `STENCILCRAFT_CONFIG_DIR` setting takes precedence over portable mode.
2. Select **A2** for the 420 × 594 mm drawing area and turn on **Use test pattern**.
   This substitutes a 25 × 20 mm page for this job only. It leaves the document intact.
3. For an offline check, inspect the picture. The square is 10 mm wide and the detached line is 5 mm to its right.
4. Install the standalone CLI from [UUNA TEK downloads](https://uunatek.com/pages/downloads).
   Choose its trusted `idrawcli.exe` with **Select idrawcli or Python…**.
   For a Python installation, select the virtual environment’s `python.exe` with the
   vendor module installed. The app uses `-I -m idrawcli` in that case, so a module
   installed only in a user site directory will not be found. The Inkscape extension alone is insufficient.
   Choose **Show model codes and driver help** to read `idrawcli --help` inside StencilCraft.
   Enter the code matching your machine in **Model code**.
   The bed selector checks the sheet size. The driver uses its own model code.
5. Enter the port shown for the plotter in Windows Device Manager, for example `COM5`.
   Leave options blank to keep the vendor settings. Pen height and ordering use the installed
   driver's values for `-u`, `-d` and `-G`. Set drawing speed in mm/min.
6. Click **Preview with driver**. This passes `-v -g 3 -o preview.svg` without a serial port.
   **Save driver preview…** saves the driver's SVG so you can check travel, orientation and scale.
   Changing the settings, document or test pattern requires a new preview.
7. For a physical test, verify that the pen holder is fitted, the origin is set, the path is clear,
   and no other application has the port open. Check the confirmation box and click **Plot on selected port**.
   Measure the square and check for a clean gap before trying artwork.

Use the plotter's physical control to stop motion. **Stop sender** terminates the local driver
process. Buffered moves may continue. Verify the machine before restarting. No automatic retry,
software pause or resume is provided.

## Scope

- Desktop only. No network service, shell script, batch queue or remote send method is added.
- Both orientations fit within the selected ISO area. The vendor driver handles rotation.
- One outline pass per visible vector shape, including unassigned artwork. Hidden layers,
  hidden contours, hidden shapes and shapes used only by guides or hidden operations are omitted.
  Placed images and paths outside the page are rejected. There is no cut compensation or fill.
- The in-app image shows input geometry. Only the saved driver preview contains the driver's
  planned path information. A successful driver exit cannot certify motion or pen height.
- The active settings stay in memory for the session. A2 is the default size. A4 through A0
  checks are available. Model codes are not inferred from paper size.
- Build with `cargo build --locked -p stencilcraft --bin stencilcraft`.
  Run `cargo test --locked -p stencilcraft --bin stencilcraft pen_plot` without connecting hardware.

The calibration paths are original geometry generated in Rust. This integration uses the
[public CLI reference, v2.2.11](https://uunatek.com/pages/uuna-tek-idraw-cli-reference)
and [A2 hardware specifications](https://nl.uunatek.com/products/idraw-h-version-pen-plotter-a2-size-handwriting-machine-xy-plotter-laser-engraver).
