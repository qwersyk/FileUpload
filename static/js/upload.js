// Upload Page JavaScript

let selectedFiles = [];

// Hide upload forms if limit reached
document.addEventListener('DOMContentLoaded', function() {
    if (typeof isValid !== 'undefined' && !isValid) {
        const uploadTabs = document.querySelector('.upload-tabs');
        const fileTab = document.getElementById('fileTab');
        const urlTab = document.getElementById('urlTab');
        const textTab = document.getElementById('textTab');
        
        if (uploadTabs) uploadTabs.style.display = 'none';
        if (fileTab) fileTab.style.display = 'none';
        if (urlTab) urlTab.style.display = 'none';
        if (textTab) textTab.style.display = 'none';
    }
});

// PIN Verification
function verifyPIN() {
    const pin = document.getElementById('pinInput').value;
    if (!pin) {
        showNotification('Please enter PIN', 'error');
        return;
    }
    
    currentPin = pin;
    document.getElementById('pinSection').style.display = 'none';
    document.getElementById('uploadSection').style.display = 'block';
    showNotification('PIN verified', 'success');
}

// Tab Switching
function switchTab(tabName, event) {
    // Hide all tabs
    document.querySelectorAll('.tab-content').forEach(tab => {
        tab.classList.remove('active');
    });
    document.querySelectorAll('.tab-btn').forEach(btn => {
        btn.classList.remove('active');
    });
    
    // Show selected tab
    document.getElementById(`${tabName}Tab`).classList.add('active');
    if (event && event.target) {
        event.target.classList.add('active');
    } else {
        // If called programmatically, find the button
        document.querySelectorAll('.tab-btn').forEach(btn => {
            if (btn.textContent.toLowerCase().includes(tabName)) {
                btn.classList.add('active');
            }
        });
    }
}

// File Upload Handling
const dropZone = document.getElementById('dropZone');
const fileInput = document.getElementById('fileInput');
const fileList = document.getElementById('fileList');
const uploadBtn = document.getElementById('uploadBtn');

// Click to browse
dropZone.addEventListener('click', (e) => {
    if (e.target.tagName !== 'BUTTON' && e.target.tagName !== 'LABEL') {
        fileInput.click();
    }
});

// Drag and drop
dropZone.addEventListener('dragover', (e) => {
    e.preventDefault();
    dropZone.classList.add('drag-over');
});

dropZone.addEventListener('dragleave', () => {
    dropZone.classList.remove('drag-over');
});

dropZone.addEventListener('drop', (e) => {
    e.preventDefault();
    dropZone.classList.remove('drag-over');
    
    const files = Array.from(e.dataTransfer.files);
    addFiles(files);
});

// File input change
fileInput.addEventListener('change', (e) => {
    const files = Array.from(e.target.files);
    addFiles(files);
});

function addFiles(files) {
    selectedFiles = [...selectedFiles, ...files];
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function removeFile(index) {
    selectedFiles.splice(index, 1);
    renderFileList();
    uploadBtn.disabled = selectedFiles.length === 0;
}

function renderFileList() {
    fileList.innerHTML = '';
    
    selectedFiles.forEach((file, index) => {
        const fileItem = document.createElement('div');
        fileItem.className = 'file-item';
        fileItem.innerHTML = `
            <div class="file-item-info">
                <i class="fas fa-file"></i>
                <span class="file-item-name">${file.name}</span>
            </div>
            <span class="file-item-size">${formatFileSize(file.size)}</span>
            <button type="button" class="btn-icon-sm btn-danger" onclick="removeFile(${index})">
                <i class="fas fa-times"></i>
            </button>
        `;
        fileList.appendChild(fileItem);
    });
}

// File Upload Form
document.getElementById('fileUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    if (selectedFiles.length === 0) {
        showNotification('Please select files', 'error');
        return;
    }
    
    uploadBtn.disabled = true;
    uploadBtn.innerHTML = '<span class="loading"></span> Uploading...';
    
    let uploadedCount = 0;
    for (const file of selectedFiles) {
        const formData = new FormData();
        formData.append('file', file);
        formData.append('type', 'file');
        formData.append('pin', currentPin);
        
        const expires = document.getElementById('fileExpires').value;
        if (expires) {
            formData.append('expires_hours', expires);
        }
        
        try {
            const response = await fetch(`/${sessionCode}/upload`, {
                method: 'POST',
                body: formData
            });
            
            const result = await response.json();
            
            if (result.success) {
                showNotification(`${file.name} uploaded successfully`, 'success');
                uploadedCount++;
            } else {
                if (result.redirect) {
                    window.location.href = result.redirect;
                    return;
                }
                showNotification(`Failed to upload ${file.name}: ${result.error}`, 'error');
            }
        } catch (error) {
            showNotification(`Network error uploading ${file.name}`, 'error');
        }
    }
    
    selectedFiles = [];
    renderFileList();
    uploadBtn.innerHTML = '<i class="fas fa-upload"></i> Upload';
    uploadBtn.disabled = true;
    document.getElementById('fileExpires').value = '';
    
    // Refresh uploaded files list
    if (uploadedCount > 0) {
        await loadUploadedFiles();
    }
});

// URL Upload Form
document.getElementById('urlUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    const formData = new FormData(e.target);
    formData.append('pin', currentPin);
    
    const submitBtn = e.target.querySelector('button[type="submit"]');
    submitBtn.disabled = true;
    submitBtn.innerHTML = '<span class="loading"></span> Saving...';
    
    try {
        const response = await fetch(`/${sessionCode}/upload`, {
            method: 'POST',
            body: formData
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('URL saved successfully', 'success');
            e.target.reset();
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save URL';
            await loadUploadedFiles();
        } else {
            if (result.redirect) {
                window.location.href = result.redirect;
                return;
            }
            showNotification(result.error || 'Failed to save URL', 'error');
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save URL';
        }
    } catch (error) {
        showNotification('Network error', 'error');
        submitBtn.disabled = false;
        submitBtn.innerHTML = '<i class="fas fa-save"></i> Save URL';
    }
});

// Text Upload Form
document.getElementById('textUploadForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    const formData = new FormData(e.target);
    formData.append('pin', currentPin);
    
    const submitBtn = e.target.querySelector('button[type="submit"]');
    submitBtn.disabled = true;
    submitBtn.innerHTML = '<span class="loading"></span> Saving...';
    
    try {
        const response = await fetch(`/${sessionCode}/upload`, {
            method: 'POST',
            body: formData
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('Text saved successfully', 'success');
            e.target.reset();
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save Text';
            await loadUploadedFiles();
        } else {
            if (result.redirect) {
                window.location.href = result.redirect;
                return;
            }
            showNotification(result.error || 'Failed to save text', 'error');
            submitBtn.disabled = false;
            submitBtn.innerHTML = '<i class="fas fa-save"></i> Save Text';
        }
    } catch (error) {
        showNotification('Network error', 'error');
        submitBtn.disabled = false;
        submitBtn.innerHTML = '<i class="fas fa-save"></i> Save Text';
    }
});

// Load uploaded files from API
async function loadUploadedFiles() {
    try {
        const url = new URL(`/api/session/${sessionCode}/uploads`, window.location.origin);
        if (currentPin) {
            url.searchParams.append('pin', currentPin);
        }
        
        const response = await fetch(url);
        const data = await response.json();
        
        if (!data.success) {
            return;
        }
        
        // Update or create uploaded files section
        let uploadedSection = document.querySelector('.uploaded-files');
        if (!uploadedSection) {
            uploadedSection = document.createElement('div');
            uploadedSection.className = 'uploaded-files';
            document.querySelector('#uploadSection').appendChild(uploadedSection);
        }
        
        if (data.uploads.length === 0) {
            uploadedSection.innerHTML = '';
            return;
        }
        
        // Build the uploads list HTML
        const uploadsHtml = data.uploads.map(upload => {
            const uploadDate = new Date(upload.uploaded_at).toLocaleString();
            let icon = 'fa-file-alt';
            let name = '';
            let size = '';
            let actions = '';
            
            if (upload.type === 'file') {
                icon = 'fa-file-alt';
                name = upload.filename;
                size = `<span class="upload-size">${formatFileSize(upload.size)}</span>`;
                actions = `
                    <a href="${upload.download_url}${currentPin ? '?pin=' + currentPin : ''}" class="btn-icon btn-icon-sm" data-tooltip="Download">
                        <i class="fas fa-download"></i>
                    </a>
                `;
            } else if (upload.type === 'url') {
                icon = 'fa-link';
                name = upload.content.length > 50 ? upload.content.substring(0, 50) + '...' : upload.content;
                actions = `
                    <a href="${upload.content}" target="_blank" class="btn-icon btn-icon-sm" data-tooltip="Open Link">
                        <i class="fas fa-external-link-alt"></i>
                    </a>
                    <a href="${upload.download_url}${currentPin ? '?pin=' + currentPin : ''}" class="btn-icon btn-icon-sm" data-tooltip="Download">
                        <i class="fas fa-download"></i>
                    </a>
                `;
            } else if (upload.type === 'text') {
                icon = 'fa-align-left';
                name = 'Text snippet';
                actions = `
                    <a href="${upload.view_url}${currentPin ? '?pin=' + currentPin : ''}" target="_blank" class="btn-icon btn-icon-sm" data-tooltip="View Text">
                        <i class="fas fa-eye"></i>
                    </a>
                    <a href="${upload.download_url}${currentPin ? '?pin=' + currentPin : ''}" class="btn-icon btn-icon-sm" data-tooltip="Download">
                        <i class="fas fa-download"></i>
                    </a>
                `;
            }
            
            return `
                <div class="upload-item">
                    <div class="upload-info">
                        <i class="fas ${icon}"></i>
                        <span class="upload-name" title="${upload.type === 'file' ? upload.filename : (upload.type === 'url' ? upload.content : 'Text snippet')}">${name}</span>
                        ${size}
                    </div>
                    <div class="upload-actions">
                        ${actions}
                    </div>
                </div>
            `;
        }).join('');
        
        uploadedSection.innerHTML = `
            <h3><i class="fas fa-list"></i> Uploaded Content (${data.uploads.length})</h3>
            <div class="uploads-list">
                ${uploadsHtml}
            </div>
        `;
        
        // Update stats
        const fileCountEl = document.getElementById('fileCount');
        const sizeCountEl = document.getElementById('sizeCount');
        const downloadCountEl = document.getElementById('downloadCount');
        
        if (fileCountEl && data.stats) {
            fileCountEl.textContent = data.stats.max_files 
                ? `${data.stats.files_count}/${data.stats.max_files}` 
                : data.stats.files_count;
        }
        
        if (sizeCountEl && data.stats) {
            sizeCountEl.textContent = data.stats.max_size_mb 
                ? `${data.stats.current_size_mb}/${data.stats.max_size_mb}` 
                : data.stats.current_size_mb;
        }
    } catch (error) {
        console.error('Failed to load uploaded files:', error);
    }
}

// Load files on page load
if (typeof isValid !== 'undefined' && isValid) {
    document.addEventListener('DOMContentLoaded', () => {
        loadUploadedFiles();
    });
}
