/**
 * In-browser client-side file conversion engine for Web Mode (Vercel).
 * All conversions occur 100% locally in browser memory using HTML5 Canvas and FileReader.
 * Zero bytes are transmitted to any server.
 */

export interface WebConversionResult {
  blob: Blob;
  fileName: string;
  mimeType: string;
  size: number;
}

export const convertImageClientSide = async (
  file: File,
  targetFormat: 'png' | 'jpg' | 'webp' | 'avif',
  quality: number = 0.8
): Promise<WebConversionResult> => {
  return new Promise((resolve, reject) => {
    const img = new Image();
    const url = URL.createObjectURL(file);

    img.onload = () => {
      URL.revokeObjectURL(url);
      const canvas = document.createElement('canvas');
      canvas.width = img.naturalWidth || img.width;
      canvas.height = img.naturalHeight || img.height;
      const ctx = canvas.getContext('2d');

      if (!ctx) {
        reject(new Error('Failed to create canvas context'));
        return;
      }

      // If output is JPEG, draw a white background first to avoid transparent pixels becoming black
      if (targetFormat === 'jpg') {
        ctx.fillStyle = '#ffffff';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
      }

      ctx.drawImage(img, 0, 0);

      const mimeType =
        targetFormat === 'png'
          ? 'image/png'
          : targetFormat === 'webp'
          ? 'image/webp'
          : targetFormat === 'avif'
          ? 'image/avif'
          : 'image/jpeg';

      const baseName = file.name.substring(0, file.name.lastIndexOf('.')) || file.name;
      const extension = targetFormat === 'jpg' ? 'jpg' : targetFormat;
      const newFileName = `${baseName}_converted.${extension}`;

      canvas.toBlob(
        (blob) => {
          if (!blob) {
            reject(new Error('Canvas toBlob failed'));
            return;
          }
          if (blob.type !== mimeType) {
            reject(new Error(`This browser does not support ${targetFormat.toUpperCase()} encoding`));
            return;
          }
          resolve({
            blob,
            fileName: newFileName,
            mimeType,
            size: blob.size,
          });
        },
        mimeType,
        quality
      );
    };

    img.onerror = () => {
      URL.revokeObjectURL(url);
      reject(new Error(`Failed to load image: ${file.name}`));
    };

    img.src = url;
  });
};

export const compressImageClientSide = async (
  file: File,
  qualityPercent: number = 75
): Promise<WebConversionResult> => {
  const quality = Math.min(Math.max(qualityPercent / 100, 0.05), 0.95);
  const extension = file.name.split('.').pop()?.toLowerCase();
  if (!['jpg', 'jpeg', 'png'].includes(extension ?? '')) {
    throw new Error('Image compression supports JPG, JPEG, and PNG files.');
  }
  const result = await convertImageClientSide(
    file,
    extension === 'png' ? 'png' : 'jpg',
    quality
  );
  return {
    ...result,
    fileName: result.fileName.replace('_converted.', '_compressed.'),
  };
};

export const triggerBlobDownload = (blob: Blob, fileName: string) => {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = fileName;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 10000);
};

export const convertImagesToPdfClientSide = async (
  files: File[]
): Promise<WebConversionResult> => {
  if (files.length === 0) {
    throw new Error('Select at least one image to create a PDF.');
  }

  const { jsPDF } = await import('jspdf');
  let pdf: InstanceType<typeof jsPDF> | null = null;

  for (const [index, file] of files.entries()) {
    const image = await new Promise<HTMLImageElement>((resolve, reject) => {
      const url = URL.createObjectURL(file);
      const img = new Image();
      img.onload = () => {
        URL.revokeObjectURL(url);
        resolve(img);
      };
      img.onerror = () => {
        URL.revokeObjectURL(url);
        reject(new Error(`Failed to load image: ${file.name}`));
      };
      img.src = url;
    });

    const width = image.naturalWidth || image.width;
    const height = image.naturalHeight || image.height;
    if (!width || !height) {
      throw new Error(`Image has invalid dimensions: ${file.name}`);
    }

    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d');
    if (!context) {
      throw new Error('Failed to create canvas context');
    }
    context.fillStyle = '#ffffff';
    context.fillRect(0, 0, width, height);
    context.drawImage(image, 0, 0);

    const dataUrl = canvas.toDataURL('image/jpeg', 0.92);
    const pageWidth = 595.28;
    const pageHeight = 841.89;
    const margin = 36;
    const availableWidth = pageWidth - margin * 2;
    const availableHeight = pageHeight - margin * 2;
    const aspect = width / height;
    const fitted =
      availableWidth / availableHeight > aspect
        ? { width: availableHeight * aspect, height: availableHeight }
        : { width: availableWidth, height: availableWidth / aspect };

    if (!pdf) {
      pdf = new jsPDF({ unit: 'pt', format: 'a4', orientation: 'portrait', compress: true });
    } else {
      pdf.addPage('a4', 'portrait');
    }

    pdf.addImage(
      dataUrl,
      'JPEG',
      (pageWidth - fitted.width) / 2,
      (pageHeight - fitted.height) / 2,
      fitted.width,
      fitted.height,
      `image-${index + 1}`,
      'FAST'
    );
  }

  if (!pdf) {
    throw new Error('No PDF document was created.');
  }

  const blob = pdf.output('blob');
  const baseName = files[0].name.includes('.')
    ? files[0].name.substring(0, files[0].name.lastIndexOf('.'))
    : files[0].name;
  const fileName = files.length === 1 ? `${baseName}.pdf` : 'images.pdf';

  return {
    blob,
    fileName,
    mimeType: 'application/pdf',
    size: blob.size,
  };
};
