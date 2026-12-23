(function () {
    var section = "After Effects Clip Importer";
    var settingsKey = "appExecutable";
    var windows = /windows/i.test($.os);
    var state = $.global.clipBridgeAfterEffects || {};
    $.global.clipBridgeAfterEffects = state;

    function readFile(file) {
        if (file.length > 262144) { throw new Error("After Effects Clip Importer returned an oversized response."); }
        file.encoding = "UTF-8";
        if (!file.open("r")) {
            throw new Error("After Effects could not read the After Effects Clip Importer response. Check that your account " +
                "can read and write the request folder, then run After Effects Clip Importer.jsx again.\n\n" +
                file.parent.fsName + "\n" + file.error);
        }
        try { return file.read(); } finally { file.close(); }
    }

    // Some ExtendScript engines omit JSON. The handoff only needs strings and an integer.
    function parseResponse(text) {
        var body = /^\s*\{([\s\S]*)\}\s*$/.exec(text);
        var member = /^\s*"(version|status|script|message)"\s*:\s*/;
        var numberValue = /^[0-9]+/;
        var stringValue = /^"((?:[^"\\\x00-\x1f]|\\(?:["\\\/bfnrt]|u[0-9a-fA-F]{4}))*)"/;
        if (!body) { throw new Error("After Effects Clip Importer returned an invalid response."); }
        var result = {};
        var rest = body[1];
        var escaped = { b: "\b", f: "\f", n: "\n", r: "\r", t: "\t" };
        while (rest.replace(/\s/g, "")) {
            var field = member.exec(rest);
            if (!field || result[field[1]] !== undefined) {
                throw new Error("After Effects Clip Importer returned an invalid response.");
            }
            // Match the key separately because ExtendScript can lose captures before an alternative.
            var key = field[1];
            rest = rest.substring(field[0].length);
            var value = (key === "version" ? numberValue : stringValue).exec(rest);
            if (!value) { throw new Error("After Effects Clip Importer returned an invalid response."); }
            result[key] = key === "version" ? Number(value[0]) :
                value[1].replace(/\\(u[0-9a-fA-F]{4}|.)/g, function (_, code) {
                    if (code.length === 5) { return String.fromCharCode(parseInt(code.substring(1), 16)); }
                    return escaped[code] === undefined ? code : escaped[code];
                });
            rest = rest.substring(value[0].length).replace(/^\s+/, "");
            if (!rest) { break; }
            if (rest.charAt(0) !== "," || !rest.substring(1).replace(/\s/g, "")) {
                throw new Error("After Effects Clip Importer returned an invalid response.");
            }
            rest = rest.substring(1);
        }
        if (result.version !== 1 || typeof result.status !== "string") {
            throw new Error("This response requires a compatible version of After Effects Clip Importer.");
        }
        return result;
    }

    function jsonString(value) {
        return '"' + value.replace(/["\\\u0000-\u001f\u007f-\uffff]/g, function (character) {
            return "\\u" + ("0000" + character.charCodeAt(0).toString(16)).slice(-4);
        }) + '"';
    }

    function projectPath(project) {
        return project.file ? project.file.fsName : null;
    }

    function sameProject(job) {
        try {
            var current = app.project;
            return current && current === job.project &&
                current.rootFolder === job.root && projectPath(current) === job.projectPath;
        } catch (error) {
            return false;
        }
    }

    function canRetryInProject(job) {
        var current = app.project;
        return sameProject(job) || (current && job.projectPath !== null &&
            projectPath(current) === job.projectPath);
    }

    function endPolling(job) {
        if (job.timer !== undefined) {
            app.cancelTask(job.timer);
            job.timer = undefined;
        }
    }

    function cleanup(job) {
        endPolling(job);
        job.request.remove();
        if (job.result.exists) { job.result.remove(); }
        // Keep the directory while the importer is reading the progress stream.
        if (!job.progress || !job.progress.exists) { job.directory.remove(); }
    }

    function reportProgress(job, status, message, completed, total) {
        if (!job.progress || !job.progress.exists) { return; }
        var record = '{"status":' + jsonString(status);
        if (message !== undefined) { record += ',"message":' + jsonString(message); }
        if (status === "progress") { record += ',"completed":' + completed + ',"total":' + total; }
        record += '}';
        // The importer owns this file. A closed importer may remove it during the import.
        try {
            if (!job.progress.open("e")) { return; }
            try {
                job.progress.encoding = "UTF-8";
                job.progress.lineFeed = "Unix";
                if (job.progress.seek(0, 2)) { job.progress.writeln(record); }
            } finally { job.progress.close(); }
        } catch (ignored) { /* Progress must never interrupt an import. */ }
    }

    function importResult(job) {
        var previous = $.global.clipBridgeImporting;
        var previousProgress = $.global.clipBridgeImportProgress;
        var lastUpdate = 0;
        $.global.clipBridgeImporting = true;
        $.global.clipBridgeImportProgress = function (message, completed, total) {
            var now = new Date().getTime();
            if (completed === 0 || now - lastUpdate >= 75 || completed === total - 1) {
                reportProgress(job, "progress", message, completed, total);
                lastUpdate = now;
            }
        };
        try {
            $.evalFile(job.script);
            reportProgress(job, "complete");
            state.job = null;
            try { app.activate(); } catch (ignored) {}
        } catch (error) {
            reportProgress(job, "error", error.message || error.toString());
            alert("After Effects could not import the package.\n\n" + (error.message || error.toString()) +
                "\n\nYou can run the exported script manually from File > Scripts > Run Script File:\n" +
                job.script.fsName, section);
        } finally {
            $.global.clipBridgeImporting = previous;
            $.global.clipBridgeImportProgress = previousProgress;
        }
    }

    function readyScript(reply) {
        var path = reply.script;
        if (typeof path !== "string") {
            throw new Error("After Effects Clip Importer returned an invalid package path.");
        }
        if (windows) {
            var drive = path.charAt(0).toUpperCase();
            var root = path.charAt(2);
            var drivePath = drive >= "A" && drive <= "Z" && path.charAt(1) === ":" &&
                (root === "\\" || root === "/");
            if (!drivePath && path.substring(0, 2) !== "\\\\") {
                throw new Error("After Effects Clip Importer returned an invalid package path.");
            }
            if (path.substring(0, 8).toUpperCase() === "\\\\?\\UNC\\") {
                path = "\\\\" + path.substring(8);
            } else if (path.substring(0, 4) === "\\\\?\\") {
                path = path.substring(4);
            }
        } else if (path.charAt(0) !== "/") {
            throw new Error("After Effects Clip Importer returned an invalid package path.");
        }
        var file = new File(path);
        if (!file.exists || File.decode(file.name) !== "Import into After Effects.jsx" ||
            !(new File(file.parent.fsName + "/manifest.json")).exists) {
            throw new Error("The exported After Effects package is missing or incomplete.");
        }
        return file;
    }

    state.poll = function () {
        var job = state.job;
        if (!job || !job.result.exists) { return; }

        try {
            var reply = parseResponse(readFile(job.result));
            cleanup(job);
            if (reply.status === "cancelled") {
                state.job = null;
                return;
            }
            if (reply.status === "error") {
                throw new Error(reply.message || "After Effects Clip Importer could not export the drawings.");
            }
            if (reply.status !== "ready") { throw new Error("After Effects Clip Importer returned an unknown status."); }
            job.script = readyScript(reply);
        } catch (error) {
            reportProgress(job, "error", error.message || error.toString());
            cleanup(job);
            state.job = null;
            alert(error.message, section);
            return;
        }

        if (sameProject(job)) {
            importResult(job);
            return;
        }
        reportProgress(job, "deferred", "The package is ready. Return to " + job.name +
            " in After Effects and run the launcher again to finish importing.");
        if (confirm("The After Effects project changed while After Effects Clip Importer was open. " +
            "The package is ready. Return to " + job.name + " and run After Effects Clip Importer again to retry, " +
            "or run the exported script manually from File > Scripts > Run Script File.\n\n" +
            "Show the export folder?", false, section)) {
            job.script.parent.execute();
        }
    };

    function resolveApp(path) {
        if (!path) { return null; }
        if (!windows && /\.app\/?$/i.test(path)) {
            var bundle = new Folder(path);
            var bundled = new File(bundle.fsName + "/Contents/MacOS/aftereffects-clip-importer");
            return bundled.exists ? { binary: bundled, bundle: bundle } : null;
        }
        var binary = new File(path);
        var expected = windows ? "aftereffects-clip-importer.exe" : "aftereffects-clip-importer";
        return binary.exists && binary.name.toLowerCase() === expected ? { binary: binary } : null;
    }

    function locateApp() {
        var candidates = [];
        var productName = "After Effects Clip Importer";
        var checkout = new File($.fileName).parent.parent;
        var binary = windows ? "aftereffects-clip-importer.exe" : "aftereffects-clip-importer";
        if (!windows) {
            // The launcher in an app bundle should open that exact build.
            var contents = checkout.parent;
            if (checkout.name === "Resources" && contents && contents.name === "Contents" && contents.parent) {
                candidates.push(contents.parent.fsName);
            }
            // Prefer local app bundles when running the launcher from a checkout.
            candidates.push(checkout.fsName + "/target/release/bundle/macos/" + productName + ".app");
            candidates.push(checkout.fsName + "/target/debug/bundle/macos/" + productName + ".app");
        }
        candidates.push(checkout.fsName + "/target/release/" + binary, checkout.fsName + "/target/debug/" + binary);
        candidates.push(checkout.fsName + "/src-tauri/target/release/" + binary,
            checkout.fsName + "/src-tauri/target/debug/" + binary);
        if (app.settings.haveSetting(section, settingsKey)) {
            candidates.push(app.settings.getSetting(section, settingsKey));
        }
        if (windows) {
            var installs = [$.getenv("LOCALAPPDATA"), $.getenv("ProgramFiles")];
            for (var i = 0; i < installs.length; i++) {
                if (installs[i]) {
                    candidates.push(installs[i] + "/" + productName + "/aftereffects-clip-importer.exe");
                }
            }
        } else {
            candidates.push("/Applications/" + productName + ".app", "~/Applications/" + productName + ".app");
        }
        for (var j = 0; j < candidates.length; j++) {
            var installed = resolveApp(candidates[j]);
            if (installed) { return installed; }
        }

        var picked = File.openDialog(windows ? "Locate aftereffects-clip-importer.exe" : "Locate " + productName + ".app");
        if (!picked) { return null; }
        var selection = resolveApp(picked.fsName);
        if (!selection) { throw new Error("Select the built " + productName + " application."); }
        return selection;
    }

    function shellQuote(text) {
        return "'" + text.replace(/'/g, "'\"'\"'") + "'";
    }

    function launch(installation, request) {
        var path = request.fsName;
        if (windows) {
            // File.execute launches asynchronously without passing through a command shell.
            var variable = "AFTEREFFECTS_CLIP_IMPORTER_AE_REQUEST";
            var previous = $.getenv(variable);
            try {
                $.setenv(variable, path);
                if ($.getenv(variable) !== path) {
                    throw new Error("After Effects could not set the importer launch request.");
                }
                if (!installation.binary.execute()) {
                    throw new Error("Could not open After Effects Clip Importer." +
                        (installation.binary.error ? "\n\n" + installation.binary.error : ""));
                }
            } finally {
                $.setenv(variable, previous || "");
            }
            return;
        }

        var command;
        if (installation.bundle) {
            var open = "/usr/bin/open -n -a " + shellQuote(installation.bundle.fsName) +
                " --args --ae-request " + shellQuote(path) + " 2>&1 && printf 'aftereffects-clip-importer-started\\n'";
            command = "/bin/sh -c " + shellQuote(open);
        } else {
            var run = shellQuote(installation.binary.fsName) + " --ae-request " + shellQuote(path) +
                " </dev/null >/dev/null 2>&1 & printf 'aftereffects-clip-importer-started\\n'";
            command = "/bin/sh -c " + shellQuote(run);
        }
        var output = String(system.callSystem(command) || "");
        if (!/(^|\r?\n)aftereffects-clip-importer-started(?:\r?\n|$)/.test(output)) {
            throw new Error("Could not open After Effects Clip Importer." + (output ? "\n\n" + output : ""));
        }
    }

    function writeRequest(project) {
        var parent = Folder.temp;
        if (!windows) {
            // macOS restricts the TemporaryItems folder returned by After Effects' Folder.temp.
            var userData = Folder.userData || new Folder("~/Library/Application Support");
            parent = new Folder(userData.fsName + "/After Effects Clip Importer");
            if (!parent.exists && !parent.create() && !parent.exists) {
                throw new Error("After Effects could not create the After Effects Clip Importer handoff folder. " +
                    "Check that your account can write to Application Support, then run After Effects Clip Importer.jsx again.\n\n" +
                    parent.fsName + "\n" + parent.error);
            }
        }
        var directory;
        for (var i = 0; i < 10; i++) {
            var suffix = new Date().getTime() + "-" + Math.floor(Math.random() * 1000000000);
            directory = new Folder(parent.fsName + "/aftereffects-clip-importer-ae-" + suffix);
            if (!directory.exists && directory.create()) { break; }
        }
        if (i === 10) {
            throw new Error("After Effects could not create a After Effects Clip Importer request. Check that your account " +
                "can write to the following folder, then run After Effects Clip Importer.jsx again.\n\n" +
                parent.fsName + "\n" + directory.error);
        }
        var path = projectPath(project);
        var job = {
            directory: directory,
            request: new File(directory.fsName + "/request.json"),
            result: new File(directory.fsName + "/result.json"),
            progress: new File(directory.fsName + "/progress.jsonl"),
            project: project,
            root: project.rootFolder,
            projectPath: path,
            name: path === null ? "Untitled Project" : File.decode(project.file.name)
        };
        try {
            var payload = '{"version":1,"result":' + jsonString(job.result.fsName) +
                ',"progress":' + jsonString(job.progress.fsName) +
                ',"project":{"name":' + jsonString(job.name) + ',"path":' +
                (path === null ? "null" : jsonString(path)) + "}}";
            job.request.encoding = "UTF-8";
            var writeHelp = "After Effects could not write the After Effects Clip Importer request. Check that your account " +
                "can write to the following folder, then run After Effects Clip Importer.jsx again.\n\n" + parent.fsName + "\n";
            if (!job.request.open("w")) { throw new Error(writeHelp + job.request.error); }
            try {
                if (!job.request.write(payload)) { throw new Error(writeHelp + job.request.error); }
            } finally {
                job.request.close();
            }
        } catch (error) {
            cleanup(job);
            throw error;
        }
        return job;
    }

    try {
        var existing = state.job;
        if (existing) {
            if (existing.script && canRetryInProject(existing)) {
                if (confirm("Import the waiting After Effects Clip Importer package into " + existing.name + "?",
                    false, section)) {
                    importResult(existing);
                }
                return;
            }
            var notice = existing.script ?
                "A package is waiting for " + existing.name + ".\n\n" + existing.script.fsName :
                "A After Effects Clip Importer import request is already open.";
            if (!confirm(notice + "\n\nStart a new request?", true, section)) { return; }
            endPolling(existing);
            state.job = null;
        }

        var allowed = app.preferences.getPrefAsLong(
            "Main Pref Section", "Pref_SCRIPTING_FILE_NETWORK_SECURITY"
        );
        if (allowed !== 1) {
            throw new Error("Enable Allow Scripts to Write Files and Access Network under " +
                "Scripting & Expressions in After Effects settings, then run After Effects Clip Importer again.");
        }
        if (!app.project) { throw new Error("Open or create an After Effects project first."); }

        var installation = locateApp();
        if (!installation) { return; }
        var job = writeRequest(app.project);
        state.job = job;
        try {
            job.timer = app.scheduleTask("$.global.clipBridgeAfterEffects.poll()", 400, true);
            launch(installation, job.request);
        } catch (launchError) {
            cleanup(job);
            state.job = null;
            throw launchError;
        }
        var location = installation.bundle || installation.binary;
        try { app.settings.saveSetting(section, settingsKey, location.fsName); } catch (ignored) {}
    } catch (error) {
        alert(error.message || error.toString(), section);
    }
})();
