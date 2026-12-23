(function () {
    function check(condition, message) {
        if (!condition) { throw new Error(message); }
    }

    function closeEnough(actual, expected) {
        return Math.abs(actual - expected) < 0.00001;
    }

    if (!app.project || app.project.numItems !== 0) {
        alert("Open an empty After Effects project before running the Clip Importer smoke test.");
        return;
    }

    var repository = new File($.fileName).parent.parent.parent;
    var script = new File(repository.fsName + "/out/aftereffects-smoke/Import into After Effects.jsx");
    if (!script.exists) {
        alert("Generate the smoke package first. See the After Effects smoke test in the README.");
        return;
    }

    var previous = $.global.clipBridgeImporting;
    var previousProgress = $.global.clipBridgeImportProgress;
    try {
        var updates = [];
        $.global.clipBridgeImporting = true;
        $.global.clipBridgeImportProgress = function (message, completed, total) {
            updates.push({message: message, completed: completed, total: total});
        };
        $.evalFile(script);
        check(updates.length === 7, "Expected one progress update per import step.");
        for (var step = 0; step < updates.length; step++) {
            check(updates[step].completed === step && updates[step].total === updates.length,
                "Expected monotonic progress for all import steps.");
        }
        check(updates[3].message === "Importing footage 1/1", "Expected footage import progress.");
        check(updates[4].message === "Creating exposure layers 1/2", "Expected layer assembly progress.");
        var cut = null;
        for (var i = 1; i <= app.project.numItems; i++) {
            var item = app.project.item(i);
            if (item instanceof CompItem && item.name === "Clip Importer Smoke Test") {
                cut = item;
                break;
            }
        }
        check(cut !== null, "Expected the imported cut composition.");
        check(cut.width === 12 && cut.height === 12, "Expected the camera output dimensions.");
        check(cut.displayStartFrame === 10 && closeEnough(cut.time, 2 / 24), "Expected source frame numbering and playhead.");
        check(closeEnough(cut.frameRate, 24) && closeEnough(cut.duration, 6 / 24), "Expected the source frame rate and duration.");

        var camera = cut.layer(1);
        var bookLayer = cut.layer("A_comp");
        check(camera.name === "2D Camera" && camera.nullLayer, "Expected the camera null at the top of the cut.");
        check(camera.property("ADBE Transform Group").property("ADBE Position").numKeys === 2, "Expected animated camera positions.");
        check(bookLayer.parent && bookLayer.parent.index === camera.index, "Expected the book precomp to follow the camera.");
        check(closeEnough(bookLayer.opacity.value, 75), "Expected the book opacity.");

        var book = bookLayer.source;
        check(book instanceof CompItem && book.width === 16 && book.height === 16, "Expected full-canvas artwork in the book.");
        check(book.numLayers === 2, "Expected two exposures.");
        var later = book.layer(1);
        var earlier = book.layer(2);
        check(earlier.source.id === later.source.id, "Expected both exposures to reuse one footage item.");
        check(closeEnough(earlier.inPoint, 0) && closeEnough(earlier.outPoint, 2 / 24), "Expected the first exposure at frames 10–11.");
        check(closeEnough(later.inPoint, 4 / 24) && closeEnough(later.outPoint, 6 / 24), "Expected the second exposure at frames 14–15.");
        alert("Clip Importer smoke test passed.");
    } catch (error) {
        alert("Clip Importer smoke test failed. " + error.message);
        throw error;
    } finally {
        $.global.clipBridgeImporting = previous;
        $.global.clipBridgeImportProgress = previousProgress;
    }
})();
