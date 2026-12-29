(function () {
    var manifest = /*__CLIP_BRIDGE_DATA__*/ null;
    var root = File($.fileName).parent;
    var duration = (manifest.end - manifest.start) / manifest.fps;
    var playhead = (manifest.current - manifest.start) / manifest.fps;
    var camera = manifest.camera || null;
    var artworkSize = manifest.size;
    var created = [];
    var isBridgeCall = $.global.clipBridgeImporting === true;
    var reportProgress = isBridgeCall && $.global.clipBridgeImportProgress;
    var files = [];
    var importCount = 0;
    var exposureCount = 0;
    var sequenceCount = 0;
    for (var i = 0; i < manifest.tracks.length; i++) {
        var track = manifest.tracks[i];
        for (var j = 0; j < track.cels.length; j++) {
            files.push(track.cels[j].file);
        }
        if (track.sequence) {
            if (track.sequence.blank) { files.push(track.sequence.blank); }
            importCount++;
            sequenceCount++;
        } else {
            importCount += track.cels.length;
            exposureCount += track.exposures.length;
        }
    }
    var total = files.length + importCount + exposureCount + sequenceCount + manifest.tracks.length + 2;
    var completed = 0;
    function progress(message) {
        if (typeof reportProgress === "function") { reportProgress(message, completed, total); }
        completed++;
    }

    function remember(item) {
        created.push(item);
        return item;
    }

    function sourceFile(relative) {
        return new File(root.fsName + "/" + relative);
    }

    for (var i = 0; i < files.length; i++) {
        progress("Checking footage " + (i + 1) + "/" + files.length);
        var file = sourceFile(files[i]);
        if (!file.exists) {
            var missing = "Missing After Effects Clip Importer footage: " + file.fsName;
            if (isBridgeCall) { throw new Error(missing); }
            alert(missing);
            return;
        }
    }

    progress("Creating the composition");
    if (!app.project) { app.newProject(); }
    var project = app.project;

    function addComp(name, folder, size) {
        var comp = remember(project.items.addComp(
            name, size[0], size[1], 1, duration, manifest.fps
        ));
        comp.parentFolder = folder;
        comp.displayStartFrame = manifest.start;
        return comp;
    }

    function addLayer(comp, source, name, start, end) {
        var layer = comp.layers.add(source, duration);
        layer.name = name;
        layer.startTime = 0;
        layer.inPoint = (start - manifest.start) / manifest.fps;
        layer.outPoint = (end - manifest.start) / manifest.fps;
        return layer;
    }

    function importFootage(file, bin, sequence) {
        var options = new ImportOptions(sourceFile(file));
        options.sequence = sequence;
        var item = remember(project.importFile(options));
        if (item.mainSource.hasAlpha) {
            item.mainSource.alphaMode = AlphaMode.STRAIGHT;
        }
        item.parentFolder = bin;
        return item;
    }

    function addSequence(comp, item, track) {
        item.name = track.name;
        item.mainSource.conformFrameRate = manifest.fps;
        var layer = comp.layers.add(item);
        layer.startTime = 0;
        layer.timeRemapEnabled = true;
        var remap = layer.property("ADBE Time Remapping");
        // After Effects hides Time Remap if all its keys are removed. Keep the
        // start key until the exposure keys have been installed.
        for (var i = remap.numKeys; i > 1; i--) { remap.removeKey(i); }

        var indices = {};
        for (var i = 0; i < track.cels.length; i++) {
            indices[track.cels[i].id] = i;
        }
        var times = [];
        var values = [];
        var spans = track.exposures;
        for (var i = 0; i < spans.length; i++) {
            if (i > 0 && spans[i - 1].end < spans[i].start) {
                times.push((spans[i - 1].end - manifest.start) / manifest.fps);
                values.push(track.cels.length * item.frameDuration);
            }
            times.push((spans[i].start - manifest.start) / manifest.fps);
            values.push(indices[spans[i].cel] * item.frameDuration);
        }
        remap.setValuesAtTimes(times, values);
        if (remap.keyTime(1) < times[0]) { remap.removeKey(1); }
        var hold = KeyframeInterpolationType.HOLD;
        for (var i = 1; i <= times.length; i++) { remap.setInterpolationTypeAtKey(i, hold, hold); }
        layer.inPoint = times[0];
        layer.outPoint = (spans[spans.length - 1].end - manifest.start) / manifest.fps;
        return layer;
    }

    function applyTrackStyle(layer, track) {
        layer.enabled = track.visible;
        layer.opacity.setValue(track.opacity * 100);
        if (BlendingMode[track.aeBlend] !== undefined) {
            layer.blendingMode = BlendingMode[track.aeBlend];
        }
    }

    function transform(layer) {
        return layer.property("ADBE Transform Group");
    }

    function sameValue(first, second) {
        return typeof first === "number" ? first === second :
            first[0] === second[0] && first[1] === second[1];
    }

    function animate(property, times, values) {
        var animated = false;
        for (var i = 1; i < values.length; i++) {
            if (!sameValue(values[0], values[i])) { animated = true; break; }
        }
        if (!animated) {
            property.setValue(values[0]);
            return;
        }
        property.setValuesAtTimes(times, values);
        var linear = KeyframeInterpolationType.LINEAR;
        var tangent = property.isSpatial ? property.keyInSpatialTangent(1) : null;
        if (tangent) {
            for (var axis = 0; axis < tangent.length; axis++) { tangent[axis] = 0; }
        }
        for (var i = 1; i <= times.length; i++) {
            property.setInterpolationTypeAtKey(i, linear, linear);
            if (tangent) {
                property.setSpatialAutoBezierAtKey(i, false);
                property.setSpatialContinuousAtKey(i, false);
                property.setSpatialTangentsAtKey(i, tangent, tangent);
            }
        }
    }

    function cameraSamples(camera, fixedCenter) {
        var samples = { times: [], position: [], scale: [], rotation: [] };
        if (!camera.frames || !camera.frames.length) { throw new Error("The 2D camera has no samples."); }
        for (var i = 0; i < camera.frames.length; i++) {
            var sample = camera.frames[i];
            samples.times.push((sample.frame - manifest.start) / manifest.fps);
            if (!fixedCenter) {
                samples.position.push(sample.position);
                samples.scale.push(sample.scale);
                samples.rotation.push(sample.rotation);
                continue;
            }
            // Undo the camera transform so artwork outside its CSP folder stays on the output guides.
            var radians = sample.rotation * Math.PI / 180;
            var cosine = Math.cos(radians);
            var sine = Math.sin(radians);
            var sx = sample.scale[0] / 100;
            var sy = sample.scale[1] / 100;
            var dx = fixedCenter[0] - sample.position[0];
            var dy = fixedCenter[1] - sample.position[1];
            samples.position.push([(cosine * dx + sine * dy) / sx, (-sine * dx + cosine * dy) / sy]);
            if (Math.abs(sx - sy) > 1e-8 && Math.abs(sine) > 1e-8) {
                if (Math.abs(cosine) > 1e-8) {
                    throw new Error("Fixed artwork cannot compensate for this 2D camera transform.");
                }
                samples.scale.push([100 / sy, 100 / sx]);
            } else {
                samples.scale.push([100 / sx, 100 / sy]);
            }
            samples.rotation.push(-sample.rotation);
        }
        return samples;
    }

    function applySamples(group, samples) {
        animate(group.property("ADBE Position"), samples.times, samples.position);
        animate(group.property("ADBE Scale"), samples.times, samples.scale);
        animate(group.property("ADBE Rotate Z"), samples.times, samples.rotation);
    }

    function addCameraControl(cut, samples) {
        var before = project.numItems;
        var control = cut.layers.addNull(duration);
        if (project.numItems > before && control.source) {
            var source = control.source;
            if (project.numItems > before + 1 && source.parentFolder.id !== project.rootFolder.id) {
                remember(source.parentFolder);
            }
            remember(source);
        }
        control.name = "2D Camera";
        control.threeDLayer = false;
        control.startTime = 0;
        control.inPoint = 0;
        control.outPoint = duration;
        var group = transform(control);
        group.property("ADBE Anchor Point").setValue([0, 0]);
        applySamples(group, samples);
        return control;
    }

    function parentArtwork(layer, control, center, canvasCenter, samples) {
        layer.setParentWithJump(control);
        var group = transform(layer);
        group.property("ADBE Anchor Point").setValue(center);
        if (samples) {
            applySamples(group, samples);
        } else {
            group.property("ADBE Position").setValue(canvasCenter);
        }
    }

    app.beginUndoGroup("Import Clip Studio animation");
    try {
        var folder = remember(project.items.addFolder(manifest.name + " - Clip Studio"));
        var cut = addComp(manifest.name, folder, camera ? camera.size : manifest.size);
        var control = camera ? addCameraControl(cut, cameraSamples(camera)) : null;
        var center = [artworkSize[0] / 2, artworkSize[1] / 2];
        var bounds = manifest.viewport || [0, 0];
        var canvasCenter = [center[0] + bounds[0], center[1] + bounds[1]];
        var fixedSamples = null;
        var books = null;
        var nestBooks = manifest.importFormat !== "imageSequence";
        var assets = remember(project.items.addFolder("Drawings"));
        assets.parentFolder = folder;
        var imported = 0;
        var exposures = 0;
        for (var i = 0; i < manifest.tracks.length; i++) {
            var track = manifest.tracks[i];
            progress("Preparing track " + (i + 1) + "/" + manifest.tracks.length + " (" + track.name + ")");
            var book = null;
            if (control && track.cameraFixed && !fixedSamples) {
                var offset = camera.fixedOffset;
                fixedSamples = cameraSamples(camera, [canvasCenter[0] + offset[0], canvasCenter[1] + offset[1]]);
            }
            var compensation = track.cameraFixed ? fixedSamples : null;
            if (nestBooks && track.kind === "animation" && !track.sequence) {
                if (!books) {
                    books = remember(project.items.addFolder("Books"));
                    books.parentFolder = folder;
                }
                book = addComp(track.name + "_comp", books, artworkSize);
            }
            if (track.cels.length) {
                var bin = remember(project.items.addFolder(track.name));
                bin.parentFolder = assets;
            }
            if (track.sequence) {
                progress("Importing footage " + (++imported) + "/" + importCount);
                var item = importFootage(track.cels[0].file, bin, true);
                progress("Mapping image sequence for " + track.name);
                var layer = addSequence(cut, item, track);
                applyTrackStyle(layer, track);
                if (control) { parentArtwork(layer, control, center, canvasCenter, compensation); }
            } else {
                var footage = {};
                var names = {};
                for (var j = 0; j < track.cels.length; j++) {
                    progress("Importing footage " + (++imported) + "/" + importCount);
                    var cel = track.cels[j];
                    footage[cel.id] = importFootage(cel.file, bin, false);
                    names[cel.id] = cel.name;
                }
                for (var j = 0; j < track.exposures.length; j++) {
                    progress("Creating exposure layers " + (++exposures) + "/" + exposureCount);
                    var exposure = track.exposures[j];
                    var name = book ? track.name + " - " + names[exposure.cel] : track.name;
                    var layer = addLayer(book || cut, footage[exposure.cel], name, exposure.start, exposure.end);
                    if (!book) {
                        applyTrackStyle(layer, track);
                        if (control) { parentArtwork(layer, control, center, canvasCenter, compensation); }
                    }
                }
            }
            if (book) {
                book.time = playhead;
                var nested = addLayer(cut, book, book.name, manifest.start, manifest.end);
                // Blend the book against the layers below it in the cut composition.
                applyTrackStyle(nested, track);
                if (control) { parentArtwork(nested, control, center, canvasCenter, compensation); }
            }
        }
        progress("Opening the finished composition");
        if (control) { control.moveToBeginning(); }
        cut.time = playhead;
        cut.openInViewer();
    } catch (error) {
        for (var i = created.length - 1; i >= 0; i--) {
            try { created[i].remove(); } catch (cleanupError) {}
        }
        if (isBridgeCall) { throw error; }
        alert("After Effects Clip Importer import failed.\n" + error.toString());
    } finally {
        app.endUndoGroup();
    }
})();
